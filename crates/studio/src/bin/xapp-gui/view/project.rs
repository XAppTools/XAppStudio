use super::*;
use iced::widget::column;
use std::path::Path;

impl App {
    fn sdk_picker(&self) -> El<'_> {
        let path = self.project.sdk.as_deref().map_or_else(
            || {
                if self.requires_sdk_selection() {
                    tr!("SDK iPhoneOS salvato o SDKROOT").into()
                } else {
                    "iPhoneOS.sdk  /  SDKROOT".into()
                }
            },
            |path| path.to_string_lossy(),
        );
        row![
            text(path)
                .size(14)
                .width(Fill)
                .wrapping(text::Wrapping::Glyph),
            action(tr!("Scegli SDK"), Some(Msg::PickSdk), false)
        ]
        .align_y(Center)
        .spacing(10)
        .into()
    }

    pub(super) fn sdk_popup<'a>(&'a self, dialog: &'a crate::sdk_dialog::Dialog) -> El<'a> {
        use crate::sdk_dialog::Event as Sdk;
        let mut content = column![
            row![
                tag(tr!("TOOLCHAIN   /   IPHONE ARM64")).color(CYAN),
                space::horizontal(),
                tag("iOS 26 / 27")
            ]
            .align_y(Center),
            heading(tr!("Configura l’SDK iPhoneOS")),
        ]
        .spacing(13);
        if let Some(msg) = &dialog.status {
            content=content.push(text(msg).size(15)).push(hint(tr!("Annulla per interrompere l’attesa o l’estrazione. Il download nel browser resta indipendente."))).push(back());
        } else {
            if let Some(sdk) = &dialog.selected {
                content = content.push(
                    text(format!(
                        "iPhoneOS {}  ·  {}",
                        sdk.version,
                        sdk.root.display()
                    ))
                    .size(15),
                );
                if dialog.issue.is_none() {
                    content = content.push(
                        text(tr!("Verifica Swift e framework completata"))
                            .size(14)
                            .color(GREEN),
                    );
                }
            } else {
                content=content.push(hint(tr!("Avvia la configurazione automatica. Il programma cerca Xcode nella cartella .xcode e in Download. Se manca, apre Apple nel browser.")));
            }
            if let Some(error) = &dialog.issue {
                content = content.push(text(error).size(14).color(WARN));
            }
            if dialog.selected.is_none() {
                content = content
                    .push(action(tr!("Avvia"), Some(Sdk::Start.into_msg()), true).width(Fill));
            }
            let required = self.requires_sdk_selection();
            if required || dialog.next == crate::sdk_dialog::Next::Change {
                content = content.push(
                    row![
                        action(tr!("Scegli cartella"), Some(Sdk::Folder.into_msg()), false)
                            .width(Fill),
                        action(tr!("Importa XIP"), Some(Sdk::Archive.into_msg()), false)
                            .width(Fill)
                    ]
                    .spacing(10),
                );
            }
            let confirm = if dialog.selected.is_some() {
                Some(action(
                    tr!("Salva e continua"),
                    Some(Sdk::Use.into_msg()),
                    true,
                ))
            } else if required {
                content = content.push(hint(tr!(
                    "Per generare l’IPA .NET scegli l’SDK iPhoneOS con le risorse Swift di Xcode."
                )));
                None
            } else {
                Some(action(
                    tr!("Continua senza SDK"),
                    Some(Sdk::Skip.into_msg()),
                    false,
                ))
            };
            content=content
                .push(hint(tr!("SDK e DDI usano la stessa copia di Xcode in .xcode. Il controllo dei checksum non autentica la firma Apple.")))
                .push(hint(tr!("La licenza standard richiede hardware Apple con macOS. Procedi solo se hai un’autorizzazione per questo sistema.")))
                .push(row![back(), space::horizontal(), confirm].spacing(8).align_y(Center));
        }
        let card = container(tile(content)).width(Fill).max_width(500);
        let shade =
            container(scrollable(container(card).center_x(Fill)).height(iced::Length::Shrink))
                .center(Fill)
                .padding(18)
                .style(|_| container::Style {
                    background: Some(Color::from_rgba8(4, 9, 16, 0.88).into()),
                    ..Default::default()
                });
        iced::widget::stack![self.primary_view(), iced::widget::opaque(shade)].into()
    }
    pub(super) fn project_view(&self) -> El<'_> {
        use crate::build::MacSigningMode;
        let mut form = column![
            heading(tr!("Compila progetto")),
            row![
                image(&*FILE).width(22),
                text(self.project.project.to_string_lossy())
                    .width(Fill)
                    .wrapping(text::Wrapping::WordOrGlyph),
                action(tr!("Cambia"), Some(Msg::ChooseProject), false)
            ]
            .align_y(Center)
            .spacing(10),
            rule::horizontal(1).style(divider)
        ]
        .spacing(12);
        if crate::build::is_manifest(&self.project.project) {
            form=form.push(tag(tr!("PROGETTO  /  XAPP.JSON")))
                .push(hint(tr!("Il comando del progetto deve generare un bundle .app o un’IPA per iPhone. Al termine potrai controllare il pacchetto e scegliere se firmarlo.")));
        } else if crate::build::xcode::is_project(&self.project.project)
            || matches!(
                self.project.component,
                Some(Component::Rust | Component::Swift)
            )
        {
            let xcode = crate::build::xcode::is_project(&self.project.project);
            if xcode {
                form = form.push(
                    row![
                        labeled_input(
                            tr!("Target o prodotto"),
                            text_input(
                                tr!("Dal progetto"),
                                self.project.target.as_deref().unwrap_or_default()
                            )
                            .on_input(Msg::TargetName)
                        ),
                        labeled_input(
                            tr!("Configurazione"),
                            text_input(
                                tr!("Dal progetto o Release"),
                                self.project.configuration.as_deref().unwrap_or_default()
                            )
                            .on_input(Msg::Configuration)
                        )
                    ]
                    .spacing(12),
                );
                form = form.push(
                    row![
                        labeled_input(
                            "Xcode scheme",
                            text_input(
                                tr!("Dal progetto"),
                                self.project.scheme.as_deref().unwrap_or_default()
                            )
                            .on_input(Msg::Scheme)
                        ),
                        labeled_input(
                            "Target triple",
                            text_input(
                                "arm64-apple-ios / universal-apple-macosx13.0",
                                self.project.triple.as_deref().unwrap_or_default()
                            )
                            .on_input(Msg::Triple)
                        )
                    ]
                    .spacing(12),
                );
                let base_triples = [
                    "arm64-apple-ios",
                    "arm64-apple-ios-simulator",
                    "x86_64-apple-ios-simulator",
                    "arm64-apple-macosx",
                    "x86_64-apple-macosx",
                    "universal-apple-macosx",
                ];
                let selected = self
                    .project
                    .triple
                    .as_deref()
                    .and_then(|triple| base_triples.iter().find(|value| triple == **value))
                    .copied();
                form = form.push(
                    row![
                        text(tr!("Destinazione Apple")),
                        pick_list(base_triples, selected, |triple| Msg::Triple(
                            triple.to_owned()
                        ))
                        .width(Fill)
                    ]
                    .spacing(12)
                    .align_y(Center),
                );
            } else if let Some(component) = self.project.component {
                form = form.push(text(component.to_string()).font(bold()));
            }
            if !self.project.is_macos() {
                form = form.push(labeled_input(
                    tr!("Versione minima iOS · iPhone ARM64"),
                    text_input(
                        if xcode {
                            tr!("Dal progetto")
                        } else {
                            tr!("Versione minima iOS")
                        },
                        self.project.ios_version.as_deref().unwrap_or_default(),
                    )
                    .on_input(Msg::IosVersion),
                ));
            } else {
                form = form.push(labeled_input(
                    tr!("Versione minima macOS"),
                    text_input(
                        tr!("Dal progetto"),
                        self.project.macos_version.as_deref().unwrap_or_default(),
                    )
                    .on_input(Msg::MacosVersion),
                ));
            }
            if self.project.requires_app_output() {
                form = form
                    .push(labeled_input(
                        "SDK",
                        text_input(
                            "iPhoneSimulator.sdk / MacOSX.sdk",
                            self.project
                                .sdk
                                .as_deref()
                                .and_then(|p| p.to_str())
                                .unwrap_or_default(),
                        )
                        .on_input(Msg::AppSdk),
                    ))
                    .push(labeled_input(
                        "Output",
                        text_input(
                            if self.project.is_macos() {
                                "Example.app / Example.zip / libExample.a"
                            } else {
                                "Example.app"
                            },
                            self.project
                                .output
                                .as_deref()
                                .and_then(|p| p.to_str())
                                .unwrap_or_default(),
                        )
                        .on_input(Msg::AppOutput),
                    ));
            } else {
                form = form.push(self.sdk_picker());
            }
            if self.project.is_macos() {
                form = form.push(
                    row![
                        text(tr!("Firma")),
                        selection(
                            &[
                                MacSigningMode::Unsigned,
                                MacSigningMode::AdHoc,
                                MacSigningMode::Identity
                            ],
                            Some(self.project.mac_signing),
                            Msg::MacSigning
                        )
                        .width(Fill)
                    ]
                    .spacing(12)
                    .align_y(Center),
                );
                if self.project.mac_signing != MacSigningMode::Unsigned {
                    form = form
                        .push(labeled_input(
                            tr!("Entitlement macOS"),
                            text_input(
                                "Entitlements.plist",
                                self.project
                                    .mac_entitlements
                                    .as_deref()
                                    .and_then(Path::to_str)
                                    .unwrap_or_default(),
                            )
                            .on_input(Msg::MacEntitlements),
                        ))
                        .push(
                            checkbox(self.project.mac_hardened_runtime)
                                .label(tr!("Runtime rinforzato"))
                                .on_toggle(Msg::MacHardenedRuntime),
                        );
                }
                if self.project.mac_signing == MacSigningMode::Identity {
                    form = form.push(labeled_input(tr!("Identità PKCS#12"), text_input("Identity.p12", self.project.mac_identity.as_deref().and_then(Path::to_str).unwrap_or_default()).on_input(Msg::MacIdentity)))
                        .push(hint(tr!("Imposta XAPP_MAC_P12_PASSWORD prima di avviare XAppStudio per un'identità protetta.")))
                        .push(labeled_input(tr!("Profilo macOS"), text_input("App.provisionprofile", self.project.mac_provision.as_deref().and_then(Path::to_str).unwrap_or_default()).on_input(Msg::MacProvision)))
                        .push(checkbox(self.project.mac_timestamp).label(tr!("Marca temporale sicura")).on_toggle(Msg::MacTimestamp));
                }
            }
            if xcode {
                form = form.push(
                    row![
                        action(tr!("Analizza"), Some(Msg::Analyze), false),
                        hint(tr!(
                            "Controlla target, estensioni e permessi senza compilare."
                        ))
                        .width(Fill)
                    ]
                    .align_y(Center)
                    .spacing(12),
                );
                if let Some(analysis) = &self.analysis {
                    form = form.push(text(analysis).size(14));
                }
            } else {
                form=form.push(hint(if self.project.component==Some(Component::Swift){tr!("Libreria ARM64. Richiede swiftc e linker compatibili con iOS.")}else{tr!("Libreria ARM64. Richiede Cargo e aarch64-apple-ios. Alcune dipendenze richiedono anche Clang e SDK.")}));
            }
        } else {
            if self
                .project
                .project
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("csproj"))
            {
                form = form.push(
                    checkbox(self.project.component == Some(Component::Ios))
                        .label(tr!("Genera IPA locale (.NET 11 iOS, ARM64)"))
                        .on_toggle(Msg::IosPackage),
                );
            }
            if self.project.component == Some(Component::Ios) {
                form = form
                    .push(self.sdk_picker())
                    .push(hint(tr!("Servono Swift e i pacchetti NuGet locali. Per una ricetta personalizzata apri xapp.json.")))
                    .push(hint(tr!("Per compilare lo storyboard di avvio, esegui setup-xibtool.ps1 o imposta XAPP_IBTOOL.")));
            } else {
                form = form
                    .push(
                        checkbox(self.project.component == Some(Component::Managed))
                            .label(tr!("Destinazione .NET ios-arm64"))
                            .on_toggle(Msg::Managed),
                    )
                    .push(hint(tr!(
                        "Build .NET Debug. Output nella cartella artifacts del progetto."
                    )));
            }
        }
        tile(
            form.push(hint(tr!(
                "Compila solo progetti attendibili. La compilazione può eseguire comandi sul PC."
            )))
            .push(
                row![
                    space::horizontal(),
                    back(),
                    action(tr!("Compila"), Some(Msg::Compile), true)
                ]
                .spacing(10),
            ),
        )
    }
}
