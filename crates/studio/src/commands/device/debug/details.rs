//! Optional USB diagnostics, sampled on demand.
use super::{session, usb_provider};
use anyhow::{Context, Result};
use idevice::{
    IdeviceService, RsdService,
    core_device_proxy::CoreDeviceProxy,
    diagnostics_relay::DiagnosticsRelayClient,
    dvt::{
        device_info::DeviceInfoClient,
        remote_server::RemoteServerClient,
        sysmontap::{SysmontapClient, SysmontapConfig},
    },
    installation_proxy::InstallationProxyClient,
    provider::UsbmuxdProvider,
    rsd::RsdHandshake,
};
use plist::{Dictionary, Value};
use std::time::Duration;
use tokio::time::timeout;

#[derive(Clone, Default)]
pub struct Details {
    pub name: Option<String>,
    pub product: Option<String>,
    pub hardware: Option<String>,
    pub build: Option<String>,
    pub architecture: Option<String>,
    pub battery: Option<u64>,
    pub charging: Option<bool>,
    pub total: Option<u64>,
    pub available: Option<u64>,
    pub apps: Option<usize>,
    pub performance: Performance,
}

#[derive(Clone, Default)]
pub struct Performance {
    pub active: Option<Duration>,
    pub cpu: Option<f64>,
    pub ram: Option<f64>,
}

fn string(values: &Dictionary, key: &str) -> Option<String> {
    values
        .get(key)?
        .as_string()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

impl Details {
    pub fn used(&self) -> Option<u64> {
        self.total?.checked_sub(self.available?)
    }

    fn set_power_and_disk(&mut self, battery: Option<&Dictionary>, disk: Option<&Dictionary>) {
        if let Some(b) = battery {
            self.battery = b
                .get("BatteryCurrentCapacity")
                .and_then(Value::as_unsigned_integer)
                .filter(|v| *v <= 100);
            self.charging = b.get("BatteryIsCharging").and_then(Value::as_boolean);
        }
        if let Some(d) = disk {
            self.total = d
                .get("TotalDiskCapacity")
                .and_then(Value::as_unsigned_integer)
                .filter(|v| *v > 0);
            self.available = d
                .get("TotalDataAvailable")
                .and_then(Value::as_unsigned_integer)
                .filter(|v| self.total.is_none_or(|total| *v <= total));
        }
    }
}

async fn product_name(provider: &UsbmuxdProvider) -> Result<Option<String>> {
    let mut relay = DiagnosticsRelayClient::connect(provider).await?;
    let keys = ["MarketingProductName", "MarketingNameString"];
    let result = relay
        .mobilegestalt(Some(keys.map(String::from).to_vec()))
        .await?
        .context(crate::tr!("MobileGestalt non disponibile"))?;
    let values = result
        .get("MobileGestalt")
        .and_then(Value::as_dictionary)
        .unwrap_or(&result);
    Ok(keys.iter().find_map(|key| string(values, key)))
}

fn active_time(value: &Value) -> Option<Duration> {
    let [ticks, numer, denom, ..] = value.as_array()?.as_slice() else {
        return None;
    };
    let nanos = u128::from(ticks.as_unsigned_integer()?)
        * u128::from(numer.as_unsigned_integer().filter(|n| *n > 0)?);
    let nanos = nanos.checked_div(u128::from(denom.as_unsigned_integer()?))?;
    Some(Duration::from_nanos(nanos.try_into().ok()?))
}

fn ram_percent(used: u64, free: u64) -> Option<f64> {
    let total = used.checked_add(free)?;
    if total == 0 {
        return None;
    }
    Some(100.0 * used as f64 / total as f64)
}

async fn performance(provider: &UsbmuxdProvider, major: u32, out: &mut Performance) -> Result<()> {
    let mut server = if major >= 17 {
        let proxy = CoreDeviceProxy::connect(provider).await?;
        let port = proxy.tunnel_info().server_rsd_port;
        let mut tunnel = proxy.create_software_tunnel()?.to_async_handle();
        let mut rsd = RsdHandshake::new(tunnel.connect(port).await?).await?;
        let mut server = RemoteServerClient::connect_rsd(&mut tunnel, &mut rsd).await?;
        server.read_message(0).await?;
        server
    } else {
        RemoteServerClient::connect(provider).await?
    };
    {
        let mut channel = server
            .make_channel("com.apple.instruments.server.services.deviceinfo")
            .await?;
        channel
            .call_method(Some("machTimeInfo"), None, true)
            .await?;
        out.active = channel
            .read_message()
            .await?
            .data
            .as_ref()
            .and_then(active_time);
    }
    let attrs = DeviceInfoClient::new(&mut server)
        .await?
        .sysmon_system_attributes()
        .await?;
    let config = SysmontapConfig {
        system_attributes: attrs
            .into_iter()
            .filter(|s| matches!(s.as_str(), "vmUsedCount" | "vmFreeCount"))
            .collect(),
        ..Default::default()
    };
    let mut tap = SysmontapClient::new(&mut server).await?;
    tap.set_config(&config).await?;
    tap.start().await?;
    let result = timeout(Duration::from_secs(3), async {
        // The first CPU sample can cover the time before sampling started.
        let mut cpu_samples = 0;
        for _ in 0..6 {
            let sample = tap.next_sample().await?;
            if let Some(cpu) = sample
                .system_cpu_usage
                .as_ref()
                .and_then(|d| d.get("CPU_TotalLoad"))
                && let Some(load) = cpu
                    .as_real()
                    .or_else(|| cpu.as_unsigned_integer().map(|n| n as f64))
                && load.is_finite()
                && load >= 0.0
            {
                cpu_samples += 1;
                if cpu_samples >= 2 {
                    out.cpu = Some(load);
                }
            }
            if let Some(values) = sample.system {
                let pages = |name| {
                    let i = config.system_attributes.iter().position(|a| a == name)?;
                    values.get(i)?.as_unsigned_integer()
                };
                if let (Some(used), Some(free)) = (pages("vmUsedCount"), pages("vmFreeCount")) {
                    out.ram = ram_percent(used, free);
                }
            }
            if out.cpu.is_some() && (out.ram.is_some() || config.system_attributes.len() < 2) {
                break;
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await;
    tap.stop().await?;
    result?
}

pub async fn read(udid: String, version: String) -> Result<Details> {
    let provider = usb_provider(udid).await?;
    let mut lockdown = session(&provider)
        .await?
        .context(crate::tr!("Verifica il pairing USB e riprova."))?;
    let values = lockdown
        .get_value(None, None)
        .await?
        .into_dictionary()
        .context(crate::tr!("Dati iOS non disponibili."))?;
    let mut details = Details {
        name: string(&values, "DeviceName"),
        hardware: string(&values, "HardwareModel"),
        build: string(&values, "BuildVersion"),
        architecture: string(&values, "CPUArchitecture"),
        ..Default::default()
    };
    let mut perf = Performance::default();
    let metrics = async {
        let major = version
            .split('.')
            .next()
            .context(crate::tr!("Versione iOS assente"))?
            .parse()?;
        performance(&provider, major, &mut perf).await
    };
    let apps = async {
        let mut proxy = InstallationProxyClient::connect(&provider).await?;
        Ok::<_, anyhow::Error>(proxy.get_apps(None, None).await?.len())
    };
    let domains = async {
        let battery = lockdown
            .get_value(None, Some("com.apple.mobile.battery"))
            .await
            .ok();
        details.set_power_and_disk(battery.as_ref().and_then(Value::as_dictionary), None);
        let disk = lockdown
            .get_value(None, Some("com.apple.disk_usage"))
            .await
            .ok();
        details.set_power_and_disk(None, disk.as_ref().and_then(Value::as_dictionary));
    };
    let limit = Duration::from_secs(6);
    let (_, product, apps, _) = futures::join!(
        timeout(limit, domains),
        timeout(limit, product_name(&provider)),
        timeout(limit, apps),
        timeout(limit, metrics)
    );
    details.product = product.ok().and_then(Result::ok).flatten();
    details.apps = apps.ok().and_then(Result::ok);
    details.performance = perf;
    Ok(details)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_and_storage_preserve_zero_and_reject_invalid_values() {
        let mut d = Details::default();
        let mut battery = Dictionary::new();
        let mut disk = Dictionary::new();
        battery.insert("BatteryCurrentCapacity".into(), 0u64.into());
        battery.insert("BatteryIsCharging".into(), false.into());
        disk.insert("TotalDiskCapacity".into(), 128_000_000_000u64.into());
        disk.insert("TotalDataAvailable".into(), 8_000_000_000u64.into());
        d.set_power_and_disk(Some(&battery), Some(&disk));
        assert_eq!(d.battery, Some(0));
        assert_eq!(d.charging, Some(false));
        assert_eq!(d.used(), Some(120_000_000_000));
        battery.insert("BatteryCurrentCapacity".into(), 101u64.into());
        disk.insert("TotalDiskCapacity".into(), 1u64.into());
        d.set_power_and_disk(Some(&battery), Some(&disk));
        assert_eq!(d.battery, None);
        assert_eq!(d.available, None);
        assert_eq!(d.used(), None);
    }

    #[test]
    fn performance_uses_device_timebase_and_page_counts() {
        let clock =
            |denom: u64| Value::Array(vec![24_000_000u64.into(), 125u64.into(), denom.into()]);
        assert_eq!(active_time(&clock(3)), Some(Duration::from_secs(1)));
        assert_eq!(active_time(&clock(0)), None);
        assert_eq!(ram_percent(30, 10), Some(75.0));
        assert_eq!(ram_percent(0, 0), None);
        assert_eq!(ram_percent(u64::MAX, 1), None);
    }
}
