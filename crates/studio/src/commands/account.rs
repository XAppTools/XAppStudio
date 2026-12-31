use anyhow::{Ok, Result};
use clap::{Args, Subcommand};
use dialoguer::Select;

use crate::{AnisetteConfiguration, auth::Account, developer::DeveloperSession};
use xstore::AccountStore;

use crate::get_data_path;
pub mod certificates;

#[derive(Debug, Args)]
#[command(arg_required_else_help = true)]
pub struct AccountArgs {
    #[command(subcommand)]
    pub command: AccountCommands,
}

#[derive(Debug, Subcommand)]
#[command(arg_required_else_help = true)]
pub enum AccountCommands {
    #[command(about = crate::tr!("Login to Apple Developer account"))]
    Login(LoginArgs),
    #[command(about = crate::tr!("Logout from Apple Developer account"))]
    Logout,
    #[command(about = crate::tr!("List all saved accounts"))]
    List,
    /// List developer teams for the selected Apple ID without a selection prompt.
    Teams {
        #[arg(long)]
        json: bool,
    },
    #[command(about = crate::tr!("Switch to a different account"))]
    Switch(SwitchArgs),
    #[command(about = crate::tr!("List certificates for a team"))]
    Certificates(CertificatesArgs),
    #[command(about = crate::tr!("List devices registered to the account"))]
    Devices(DevicesArgs),
    #[command(about = crate::tr!("Register a new device"))]
    RegisterDevice(RegisterDeviceArgs),
    #[command(about = crate::tr!("List all app IDs for a team"))]
    AppIds(AppIdsArgs),
}

#[derive(Debug, Args)]
pub struct LoginArgs {
    #[arg(help = crate::tr!("Apple ID email"))]
    #[arg(short = 'u', long = "username", value_name = "EMAIL")]
    pub username: Option<String>,
    #[arg(help = crate::tr!("Send the Anisette identifier and ADI data to mac-ani.jkcoxson.com for this session"))]
    #[arg(long)]
    pub remote_mac: bool,
}

#[derive(Debug, Args)]
pub struct CertificatesArgs {
    #[arg(help = crate::tr!("Team ID to list certificates for"))]
    #[arg(short = 't', long = "team", value_name = "TEAM_ID")]
    pub team_id: Option<String>,
    #[arg(help = crate::tr!("Filter by certificate type (development, distribution)"))]
    #[arg(long = "type", value_name = "TYPE")]
    pub cert_type: Option<String>,
}

#[derive(Debug, Args)]
pub struct DevicesArgs {
    #[arg(help = crate::tr!("Team ID to list devices for"))]
    #[arg(short = 't', long = "team", value_name = "TEAM_ID")]
    pub team_id: Option<String>,
    #[arg(help = crate::tr!("Filter by device platform (ios, tvos, watchos)"))]
    #[arg(long = "platform", value_name = "PLATFORM")]
    pub platform: Option<String>,
}

#[derive(Debug, Args)]
pub struct RegisterDeviceArgs {
    #[arg(help = crate::tr!("Team ID to list devices for"))]
    #[arg(short = 't', long = "team", value_name = "TEAM_ID")]
    pub team_id: Option<String>,
    #[arg(help = crate::tr!("Device UDID"))]
    #[arg(short = 'u', long = "udid", value_name = "UDID", required = true)]
    pub udid: String,
    #[arg(help = crate::tr!("Device name"))]
    #[arg(short = 'n', long = "name", value_name = "NAME", required = true)]
    pub name: String,
}

#[derive(Debug, Args)]
pub struct AppIdsArgs {
    #[arg(help = crate::tr!("Team ID to list app IDs for"))]
    #[arg(short = 't', long = "team", value_name = "TEAM_ID")]
    pub team_id: Option<String>,
}

#[derive(Debug, Args)]
pub struct SwitchArgs {
    #[arg(help = crate::tr!("Email of the account to switch to"))]
    #[arg(value_name = "EMAIL", required = true)]
    pub email: String,
}

pub async fn execute(args: AccountArgs) -> Result<()> {
    match args.command {
        AccountCommands::Login(login_args) => login(login_args, LoginMode::Save).await,
        AccountCommands::Logout => logout().await,
        AccountCommands::List => list_accounts().await,
        AccountCommands::Teams { json } => {
            let rows = list_teams(None).await?;
            if json {
                println!("{}", serde_json::to_string(&rows)?)
            } else {
                for team in rows {
                    let kind = if team.personal {
                        "Personal Team"
                    } else {
                        &team.kind
                    };
                    println!("{}  {}  {}  {}", team.id, team.name, kind, team.status);
                }
            }
            Ok(())
        }
        AccountCommands::Switch(switch_args) => switch_account(switch_args).await,
        AccountCommands::Certificates(cert_args) => certificates(cert_args).await,
        AccountCommands::Devices(device_args) => devices(device_args).await,
        AccountCommands::RegisterDevice(register_args) => register_device(register_args).await,
        AccountCommands::AppIds(app_id_args) => app_ids(app_id_args).await,
    }
}

async fn load_accounts() -> Result<AccountStore> {
    let path = get_data_path()?.join("accounts.dpapi");
    Ok(AccountStore::load(&Some(path)).await?)
}

fn account_config(root: std::path::PathBuf, remote_mac: bool) -> AnisetteConfiguration {
    let config = AnisetteConfiguration::default();
    if remote_mac {
        // Keep the Mac identity separate from local ADI and legacy provider state.
        config
            .with_remote_v3()
            .set_configuration_path(root.join("mac-omnisette"))
    } else {
        config.set_configuration_path(root)
    }
}

fn restored_config(
    root: std::path::PathBuf,
    account: &xstore::GsaAccount,
) -> Result<AnisetteConfiguration> {
    let config = account_config(root, account.remote_mac())
        .with_serial_provisioning(account.serial_provisioning());
    // Older Linux sessions used automatic selection and saved remote state
    // alongside the local identifier, without recording the provider.
    #[cfg(target_os = "linux")]
    if !account.remote_mac() {
        let dir = config.provisioning_path();
        if dir.join("state.plist").try_exists()? && !dir.join("identifier").try_exists()? {
            return Ok(config.with_remote_v3());
        }
    }
    Ok(config)
}

#[cfg(target_os = "linux")]
#[test]
fn legacy_remote_mac_restores_the_original_linux_identity() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for serial in [false, true] {
        let account = xstore::GsaAccount::new(
            "test@example.invalid".into(),
            "Test".into(),
            "123".into(),
            "token".into(),
            "TEAM123456".into(),
        )
        .with_serial_provisioning(serial);
        let dir = if serial {
            root.join("adi-v2")
        } else {
            root.to_owned()
        };
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("state.plist"), []).unwrap();
        let config = restored_config(root.to_owned(), &account).unwrap();
        assert!(config.remote_v3_only());
        assert_eq!(config.provisioning_path(), dir);
        assert!(!account_config(root.to_owned(), false).remote_v3_only());
        std::fs::write(dir.join("identifier"), [1; 16]).unwrap();
        assert!(
            !restored_config(root.to_owned(), &account)
                .unwrap()
                .remote_v3_only()
        );
    }
}

#[test]
fn remote_mac_uses_separate_state_only_for_the_selected_account() {
    let root = tempfile::tempdir().unwrap();
    let local = account_config(root.path().to_owned(), false);
    assert!(!local.remote_v3_only());
    assert!(local.serial_provisioning());
    assert_eq!(local.configuration_path(), root.path());
    let remote = account_config(root.path().to_owned(), true);
    assert!(remote.remote_v3_only());
    assert!(remote.serial_provisioning());
    assert_eq!(
        remote.configuration_path(),
        &root.path().join("mac-omnisette")
    );
    assert!(!remote.configuration_path().exists());
}

pub async fn get_authenticated_account(expected_email: Option<&str>) -> Result<DeveloperSession> {
    let settings = load_accounts().await?;

    let gsa_account = settings.selected_account().ok_or_else(|| {
        anyhow::anyhow!(crate::tr!(
            "No account selected. Please login first using 'xapp-signer account login'"
        ))
    })?;
    anyhow::ensure!(
        expected_email.is_none_or(|email| email == gsa_account.email()),
        crate::tr!("La sessione Apple è cambiata. Riapri XAppStudio e verifica l’account.")
    );

    let anisette_config = restored_config(get_data_path()?, gsa_account)?;
    if anisette_config.remote_v3_only() {
        log::info!(
            "{}",
            crate::tr!(
                "Anisette su Mac remoto tramite {}",
                omnisette::DEFAULT_ANISETTE_URL_V3
            )
        );
    }
    log::info!(
        "{}",
        crate::tr!("Ripristino della sessione Apple in corso...")
    );

    let session = DeveloperSession::new(
        gsa_account.adsid().clone(),
        gsa_account.xcode_gs_token().clone(),
        anisette_config,
    )
    .await?;

    Ok(session)
}

#[derive(Clone, Copy)]
enum LoginMode {
    Save,
    Diagnose,
}

pub async fn diagnose_login(remote_mac: bool) -> Result<()> {
    if !remote_mac {
        anyhow::ensure!(
            crate::auth::anisette_data::local::ready(&get_data_path()?)?,
            crate::tr!("Provider locale assente. Nessun download eseguito.")
        );
    }
    println!(
        "{}",
        crate::tr!("Accesso reale ad Apple. La sessione non verrà salvata.")
    );
    crate::auth::transport::DIAGNOSTIC
        .scope(
            (),
            login(
                LoginArgs {
                    username: None,
                    remote_mac,
                },
                LoginMode::Diagnose,
            ),
        )
        .await
        .map_err(|err| match err.downcast_ref::<crate::SigningError>() {
            Some(crate::SigningError::NoDeveloperTeam) => err,
            Some(crate::SigningError::DeveloperApi { result_code, .. }) => {
                anyhow::anyhow!(crate::tr!(
                    "Apple Developer ha rifiutato la richiesta dei team (codice {result_code}).",
                ))
            }
            Some(crate::SigningError::Anisette(_)) => anyhow::anyhow!(crate::tr!(
                "Preparazione Anisette non riuscita. Controlla il provider e la rete."
            )),
            _ => anyhow::anyhow!(crate::tr!(
                "Diagnosi interrotta. Accesso Apple non confermato."
            )),
        })
}

async fn login(args: LoginArgs, mode: LoginMode) -> Result<()> {
    let tfa_closure = |req: crate::auth::TwoFactorRequest| -> std::result::Result<
        crate::auth::TwoFactorAction,
        String,
    > {
        use crate::auth::{TwoFactorAction, TwoFactorMethod};

        let can_use_sms = !req.trusted_phone_numbers.is_empty();
        if req.retry {
            eprintln!("{}", crate::tr!("Invalid or expired verification code. Enter a six-digit code."));
        }
        let prompt = match req.method {
            TwoFactorMethod::ChoosePhone => "",
            TwoFactorMethod::Sms if can_use_sms => crate::tr!("Enter the SMS code, or type 'sms' to request another"),
            TwoFactorMethod::Sms => crate::tr!("Enter the code sent via SMS"),
            TwoFactorMethod::Device if can_use_sms => {
                crate::tr!("Enter the device code, or type 'sms' to receive it by text message")
            }
            TwoFactorMethod::Device => crate::tr!("Enter the code shown on your trusted device"),
        };
        let input = if req.method == TwoFactorMethod::ChoosePhone {
            "sms".to_owned()
        } else {
            dialoguer::Password::new().with_prompt(prompt).interact()
                .map_err(|e| e.to_string())?
        };
        let input = input.trim();

        if input.eq_ignore_ascii_case("sms") && can_use_sms {
            let id = if req.trusted_phone_numbers.len() == 1 {
                req.trusted_phone_numbers[0].id
            } else {
                let labels: Vec<String> = req
                    .trusted_phone_numbers
                    .iter()
                    .enumerate()
                    .map(|(index, p)| if p.last_two_digits.is_empty() {
                        crate::tr!("Trusted phone {}", index + 1)
                    } else {
                        crate::tr!("Phone ending in {}", p.last_two_digits)
                    })
                    .collect();
                let choice = Select::new()
                    .with_prompt(crate::tr!("Send SMS to which number?"))
                    .items(&labels)
                    .default(0)
                    .interact()
                    .map_err(|e| e.to_string())?;
                req.trusted_phone_numbers[choice].id
            };
            return std::result::Result::Ok(TwoFactorAction::SendSms(id));
        }

        std::result::Result::Ok(TwoFactorAction::SubmitCode(input.to_string()))
    };

    if args.remote_mac {
        println!(
            "{}",
            crate::tr!(
                "Per l’accesso e le firme con questa sessione, {} riceve l’identificativo Anisette e i dati ADI. Solo Apple riceve le credenziali e i codici.",
                omnisette::DEFAULT_ANISETTE_URL_V3
            )
        );
    }
    let username = if let Some(user) = args.username {
        user
    } else if matches!(mode, LoginMode::Diagnose) {
        dialoguer::Password::new()
            .with_prompt("Apple ID")
            .interact()?
    } else {
        log::info!("{}", crate::tr!("Enter Apple ID email:"));
        let mut input = String::new();
        std::io::stdin().read_line(&mut input)?;
        input.trim().to_string()
    };

    println!("{}", crate::tr!("Logging in..."));
    authenticate_with_prompt(
        username,
        args.remote_mac,
        || {
            dialoguer::Password::new()
                .with_prompt(crate::tr!("Apple ID password"))
                .interact()
                .map_err(|e| crate::SigningError::ExtraStep(e.to_string()))
        },
        tfa_closure,
        mode,
    )
    .await
}

/// Credentials stay in memory. Persist the session only after Apple accepts the challenge.
pub async fn authenticate(
    username: String,
    password: String,
    tfa_closure: impl Fn(
        crate::auth::TwoFactorRequest,
    ) -> std::result::Result<crate::auth::TwoFactorAction, String>,
) -> Result<()> {
    authenticate_with_provider(username, password, false, tfa_closure).await
}

pub async fn authenticate_with_provider(
    username: String,
    password: String,
    remote_mac: bool,
    tfa_closure: impl Fn(
        crate::auth::TwoFactorRequest,
    ) -> std::result::Result<crate::auth::TwoFactorAction, String>,
) -> Result<()> {
    authenticate_with_prompt(
        username,
        remote_mac,
        || std::result::Result::Ok(password),
        tfa_closure,
        LoginMode::Save,
    )
    .await
}

async fn authenticate_with_prompt(
    username: String,
    remote_mac: bool,
    password: impl FnOnce() -> std::result::Result<String, crate::SigningError>,
    tfa_closure: impl Fn(
        crate::auth::TwoFactorRequest,
    ) -> std::result::Result<crate::auth::TwoFactorAction, String>,
    mode: LoginMode,
) -> Result<()> {
    anyhow::ensure!(!username.trim().is_empty(), crate::tr!("Apple ID required"));
    let anisette_config = account_config(get_data_path()?, remote_mac);

    let account = Account::new(anisette_config)
        .await?
        .login_with_prompt(&username, password, tfa_closure)
        .await?;

    if matches!(mode, LoginMode::Diagnose) {
        let session = DeveloperSession::using_account(account).await?;
        let teams = session.signing_teams().await?;
        println!(
            "{}",
            crate::tr!(
                "Token ricevuto e accesso ai team Apple Developer verificato. Sessione non salvata."
            )
        );
        if teams.iter().any(|team| team.is_personal()) {
            println!("{}", crate::tr!("Personal Team gratuito rilevato."));
        } else {
            println!(
                "{}",
                crate::tr!(
                    "Nessun Personal Team gratuito identificato nei dati ricevuti da Apple."
                )
            );
        }
        return Ok(());
    }

    let mut settings = load_accounts().await?;
    let saved = account.into_stored_account(username).await?;
    settings.accounts_add(saved).await?;

    log::info!(
        "{}",
        crate::tr!("Successfully logged in and account saved.")
    );

    Ok(())
}

pub async fn selected_email() -> Result<Option<String>> {
    let settings = load_accounts().await?;
    Ok(settings
        .selected_account()
        .map(|account| account.email().clone()))
}

pub async fn logout() -> Result<()> {
    let mut settings = load_accounts().await?;

    let email = settings
        .selected_account()
        .ok_or_else(|| anyhow::anyhow!(crate::tr!("No account currently logged in")))?
        .email()
        .clone();

    settings.accounts_remove(&email).await?;

    log::info!(
        "{}",
        crate::tr!("Successfully logged out and removed account.")
    );

    Ok(())
}

pub(crate) async fn verify_team(session: &DeveloperSession, id: &str) -> Result<()> {
    anyhow::ensure!(
        session
            .signing_teams()
            .await?
            .iter()
            .any(|team| team.team_id == id),
        crate::tr!("Invalid team selection")
    );
    Ok(())
}

async fn session_for_team(team_id: Option<String>) -> Result<(DeveloperSession, String)> {
    let session = get_authenticated_account(None).await?;
    let team_id = match team_id {
        Some(id) => id,
        None => teams(&session, terminal_team).await?,
    };
    Ok((session, team_id))
}

async fn certificates(args: CertificatesArgs) -> Result<()> {
    let (session, team_id) = session_for_team(args.team_id).await?;

    let p = session.qh_list_certs(&team_id).await?.certificates;

    log::info!("{:#?}", p);

    Ok(())
}

async fn devices(args: DevicesArgs) -> Result<()> {
    let (session, team_id) = session_for_team(args.team_id).await?;

    let p = session.qh_list_devices(&team_id).await?.devices;

    log::info!("{:#?}", p);

    Ok(())
}

async fn register_device(args: RegisterDeviceArgs) -> Result<()> {
    let (session, team_id) = session_for_team(args.team_id).await?;

    let p = session
        .qh_add_device(&team_id, &args.name, &args.udid)
        .await?
        .device;

    log::info!("{:#?}", p);

    Ok(())
}

pub fn terminal_team(names: Vec<String>) -> Result<usize> {
    Ok(Select::new().items(&names).default(0).interact()?)
}

pub use crate::developer::teams;

pub async fn app_ids(args: AppIdsArgs) -> Result<()> {
    let (session, team_id) = session_for_team(args.team_id).await?;

    let p = session.v1_list_app_ids(&team_id, None).await?.data;

    log::info!("{:#?}", p);

    Ok(())
}

#[derive(serde::Serialize)]
pub struct DeveloperTeam {
    id: String,
    name: String,
    personal: bool,
    kind: String,
    status: String,
}

pub async fn list_teams(email: Option<&str>) -> Result<Vec<DeveloperTeam>> {
    let session = get_authenticated_account(email).await?;
    Ok(session
        .signing_teams()
        .await?
        .iter()
        .map(|t| DeveloperTeam {
            id: t.team_id.clone(),
            name: t.name.clone(),
            personal: t.is_personal(),
            kind: t._type.clone(),
            status: t.status.clone(),
        })
        .collect())
}

async fn list_accounts() -> Result<()> {
    let settings = load_accounts().await?;

    let accounts = settings.accounts();

    if accounts.is_empty() {
        log::info!(
            "{}",
            crate::tr!("No accounts found. Use 'account login' to add an account.")
        );
        return Ok(());
    }

    let selected_email = settings.selected_account().map(|a| a.email());

    log::info!("{}", crate::tr!("Saved accounts:"));
    for (email, account) in accounts {
        let selected = if Some(email) == selected_email {
            crate::tr!("(selected)")
        } else {
            ""
        };

        log::info!(" [{}] {} {}", account.first_name(), email, selected);
    }

    Ok(())
}

async fn switch_account(args: SwitchArgs) -> Result<()> {
    let mut settings = load_accounts().await?;

    match settings.account_select(&args.email).await {
        Err(xstore::Error::Parse) => anyhow::bail!(crate::tr!(
            "Account '{}' not found. Use 'account list' to see available accounts.",
            args.email
        )),
        result => result?,
    }

    log::info!("{}", crate::tr!("Switched to account: {}", args.email));

    Ok(())
}
