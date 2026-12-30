//! Development certificates for the selected Apple account. Keep DER data out of UI state.
use crate::developer::qh::certs::Cert;
use anyhow::{Context, Result, ensure};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Active {
    pub id: String,
    pub serial: String,
    pub name: String,
    pub machine: Option<String>,
    pub expires: plist::Date,
}

#[derive(Clone)]
pub struct Inventory {
    pub email: String,
    pub team: String,
    pub entries: Vec<Active>,
    pub revoked: Option<String>,
}

fn active(certs: Vec<Cert>, now: SystemTime) -> Result<Vec<Active>> {
    let mut entries = Vec::new();
    for c in certs {
        if c.status != "Issued" || SystemTime::from(c.expiration_date) <= now {
            continue;
        }
        ensure!(
            !c.serial_number.trim().is_empty() && !c.certificate_id.trim().is_empty(),
            crate::tr!("Apple ha restituito un certificato senza identificativo o seriale.")
        );
        entries.push(Active {
            id: c.certificate_id,
            serial: c.serial_number,
            name: c.name,
            machine: c.machine_name,
            expires: c.expiration_date,
        });
    }
    entries.sort_by_key(|c| SystemTime::from(c.expires));
    Ok(entries)
}

fn validate_target(entries: &[Active], target: &Active) -> Result<()> {
    let mut matches = entries
        .iter()
        .filter(|c| c.serial.eq_ignore_ascii_case(&target.serial));
    ensure!(
        matches.next() == Some(target) && matches.next().is_none(),
        crate::tr!(
            "Certificato cambiato, assente o ambiguo. Riapri Certificati e verifica il seriale."
        )
    );
    Ok(())
}

/// Recheck the selected account and the exact team before submitting a confirmed serial.
pub async fn manage(
    email: String,
    team: Option<String>,
    revoke: Option<Active>,
    choose: impl FnOnce(Vec<String>) -> Result<usize>,
) -> Result<Inventory> {
    let session = super::get_authenticated_account(Some(&email)).await?;
    let team = match team {
        Some(id) => {
            ensure!(
                session
                    .signing_teams()
                    .await?
                    .iter()
                    .any(|t| t.team_id == id),
                crate::tr!("Team non disponibile. Riapri Certificati.")
            );
            id
        }
        None => {
            ensure!(revoke.is_none(), crate::tr!("Seleziona prima il team."));
            super::teams(&session, choose).await?
        }
    };
    let list = || async {
        let response = session.qh_list_certs(&team).await?;
        active(response.certificates, SystemTime::now())
    };
    let mut entries = list().await?;
    let revoked = if let Some(target) = revoke {
        validate_target(&entries, &target)?;
        session.qh_revoke_cert(&team, &target.serial).await
            .context(crate::tr!("Revoca non confermata. Riapri Certificati per controllare lo stato prima di riprovare."))?;
        entries = list().await.context(crate::tr!(
            "Revoca accettata. Riapri Certificati per aggiornare l’elenco."
        ))?;
        Some(target.serial)
    } else {
        None
    };
    Ok(Inventory {
        email,
        team,
        entries,
        revoked,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn cert(serial: &str, status: &str, seconds: u64) -> Cert {
        let mut data = plist::Dictionary::new();
        for (key, value) in [
            ("name", "Test"),
            ("serialNumber", serial),
            ("certificateId", "ID"),
            ("status", status),
        ] {
            data.insert(key.into(), value.into());
        }
        data.insert("statusCode".into(), 0i64.into());
        data.insert(
            "expirationDate".into(),
            plist::Value::Date((UNIX_EPOCH + Duration::from_secs(seconds)).into()),
        );
        plist::from_value(&plist::Value::Dictionary(data)).unwrap()
    }

    #[test]
    fn certificates_filter_expired_and_revoked_and_sort_by_expiry() {
        let entries = active(
            vec![
                cert("A", "Issued", 30),
                cert("B", "Revoked", 40),
                cert("C", "Issued", 10),
                cert("D", "Issued", 20),
            ],
            UNIX_EPOCH + Duration::from_secs(10),
        )
        .unwrap();
        assert_eq!(
            entries
                .iter()
                .map(|c| c.serial.as_str())
                .collect::<Vec<_>>(),
            ["D", "A"]
        );
        assert!(active(vec![cert("", "Issued", 30)], UNIX_EPOCH).is_err());
    }

    #[test]
    fn certificates_require_an_unchanged_unique_target() {
        let mut entries = active(vec![cert("AA", "Issued", 30)], UNIX_EPOCH).unwrap();
        let target = entries[0].clone();
        assert!(validate_target(&entries, &target).is_ok());
        assert!(validate_target(&[], &target).is_err());
        entries[0].id = "changed".into();
        assert!(validate_target(&entries, &target).is_err());
        entries[0].serial = "aa".into();
        entries.insert(0, target.clone());
        assert!(validate_target(&entries, &target).is_err());
    }
}
