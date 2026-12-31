use clap::{Arg, ArgAction, Command, CommandFactory, FromArgMatches};
use xapp_signer::commands::{self, Cli, Commands};
use xapp_signer::tr;

fn localized_help(mut command: Command) -> Command {
    let mut template = format!("{{about-with-newline}}\n{} {{usage}}", tr!("Usage:"));
    if command.has_subcommands() {
        template.push_str(&format!("\n\n{}\n{{subcommands}}", tr!("Commands:")));
    }
    if command.get_positionals().next().is_some() {
        template.push_str(&format!("\n\n{}\n{{positionals}}", tr!("Arguments:")));
    }
    template.push_str(&format!("\n\n{}\n{{options}}", tr!("Options:")));
    if command.get_version().is_some() {
        command = command.disable_version_flag(true).arg(
            Arg::new("version")
                .short('V')
                .long("version")
                .action(ArgAction::Version)
                .help(tr!("Print version")),
        );
    }
    command
        .help_template(template)
        .disable_help_flag(true)
        .arg(
            Arg::new("help")
                .short('h')
                .long("help")
                .action(ArgAction::Help)
                .help(tr!("Print help")),
        )
        .mut_subcommands(localized_help)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let preference = xapp_signer::i18n::init();
    let mut matches = localized_help(Cli::command()).get_matches();
    let cli = Cli::from_arg_matches_mut(&mut matches).unwrap_or_else(|error| error.exit());
    // Machine-readable diagnostics must work even when the preference file is invalid.
    if matches!(&cli.command, Commands::Build(args) if args.json) {
        xapp_signer::i18n::use_machine_language();
    } else {
        preference?;
    }
    if !matches!(
        &cli.command,
        Commands::Doctor {
            apple_auth: true,
            ..
        }
    ) {
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    }
    let _ = rustls::crypto::ring::default_provider().install_default();
    match cli.command {
        Commands::Renewal(command) => {
            use commands::renewal::{self, Renewal};
            match command {
                Renewal::Run { data } => renewal::run(&data).await?,
                Renewal::Add {
                    ipa,
                    udid,
                    allow_missing_multicast,
                    at_logon,
                    dry_run,
                } => println!(
                    "{}",
                    renewal::add(ipa, udid, allow_missing_multicast, at_logon, dry_run)?
                ),
                Renewal::List => println!("{}", serde_json::to_string(&renewal::list()?)?),
                Renewal::Remove { name } => renewal::remove(&name)?,
            }
        }
        Commands::Tools(args) => println!("{}", serde_json::to_string_pretty(&args.run()?)?),
        Commands::BuildServer {
            project,
            sdk,
            target,
            scheme,
            triple,
        } => commands::build::xcode::editor::serve(project, sdk, target, scheme, triple)?,
        Commands::Connect(args) => {
            println!("{}", serde_json::to_string_pretty(&args.run().await?)?)
        }
        Commands::Dev(args) => commands::dev::execute(args).await?,
        Commands::Launch(args) => commands::device::launch(args).await?,
        Commands::Uninstall(args) => commands::device::uninstall(args).await?,
        Commands::New(args) => commands::new::create(args)?,
        Commands::Build(args) => commands::build::execute(args)?,
        Commands::SetupIos { tools_only } => commands::build::setup_ios(tools_only)?,
        Commands::Devices { show_udid, wifi } => {
            let usb = commands::device::devices(wifi).await?;
            let count = usb.len();
            if wifi {
                println!("Wi-Fi devices: {count}");
                anyhow::ensure!(count > 0, "Pair over USB and enable Wi-Fi sync first");
            } else {
                println!("{}", xapp_signer::tr!("USB devices: {count}",));
            }
            if show_udid {
                for d in usb {
                    println!("{}", d.udid);
                }
            }
            anyhow::ensure!(
                count > 0,
                xapp_signer::tr!("Unlock the iPhone, connect the USB cable and trust the PC")
            );
        }
        Commands::Anisette {
            apk,
            check_rotation,
        } => {
            use xapp_signer::auth::anisette_data::{AnisetteData, local};
            let path = xapp_signer::get_data_path()?;
            if let Some(apk) = apk {
                local::install(&path, std::fs::File::open(apk)?)?;
            }
            let config = xapp_signer::AnisetteConfiguration::default().set_configuration_path(path);
            let data = AnisetteData::new(config).await?;
            if check_rotation {
                println!(
                    "{}",
                    xapp_signer::tr!("Verifica del rinnovo Anisette in corso. Attendi 35 secondi.")
                );
                data.check_rotation().await?;
                println!("{}", xapp_signer::tr!("Rinnovo Anisette verificato."));
            }
            println!(
                "{}",
                xapp_signer::tr!(
                    "Anisette locale pronta. Dati di autenticazione generati senza accesso all’account."
                )
            );
        }
        Commands::Doctor {
            apple_auth: true,
            remote_mac,
            ..
        } => commands::account::diagnose_login(remote_mac).await?,
        Commands::Doctor {
            apple_routing: true,
            ..
        } => {
            println!(
                "{}",
                xapp_signer::tr!("Lookup anonimo Apple, senza accesso né verifica 2FA.")
            );
            for (name, url) in xapp_signer::auth::account::apple_routing().await? {
                println!("{name} = {url}");
            }
        }
        Commands::Doctor { .. } => commands::entitlements::doctor().await?,
        Commands::Inspect { package } => {
            commands::entitlements::inspect(package, false, None, false)?
        }
        Commands::Verify {
            package,
            original,
            allow_missing_multicast,
        } => commands::entitlements::inspect(package, true, original, allow_missing_multicast)?,
        Commands::Sign(args) => commands::sign::execute(args).await?,
        Commands::MachO(args) => commands::macho::execute(args).await?,
        Commands::Account(args) => commands::account::execute(args).await?,
        Commands::Device(args) => commands::device::execute(args).await?,
    }

    Ok(())
}
