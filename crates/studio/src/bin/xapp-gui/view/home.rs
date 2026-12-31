use super::*;
use iced::widget::column;

impl App {
    pub(super) fn home_view(&self) -> El<'_> {
        let base = iced::widget::responsive(|size| self.home(size));
        if let Page::Signing(draft) = &self.page {
            use iced::widget::{opaque, stack};
            let dialog = container(
                container(Self::signing_dialog(draft))
                    .max_width(600)
                    .max_height(490)
                    .padding(18),
            )
            .center(Fill)
            .style(|_| container::Style {
                background: Some(Color::from_rgba(0., 0., 0., 0.72).into()),
                ..Default::default()
            });
            return stack![base, opaque(dialog)].into();
        }
        base.into()
    }
    fn home(&self, size: iced::Size) -> El<'_> {
        let compact = size.width < 700.;
        let short = size.height < 520.;
        let padding = if compact { 12 } else { 22 };
        let gap = if short {
            8
        } else if self.file.is_some() {
            10
        } else {
            14
        };
        let mut body = column![self.error_notice()].spacing(gap);
        if self.update_notice {
            body = body.push(tile(
                row![
                    text(self.release_status()).width(Fill).size(14),
                    action(tr!("Impostazioni"), Some(Msg::Settings), true),
                    action(
                        tr!("Chiudi"),
                        Some(Msg::Update(crate::updates::Event::Dismiss)),
                        false
                    )
                ]
                .spacing(8)
                .align_y(Center),
            ));
        }
        if let Some(target) = &self.renewal {
            body = body.push(tile(
                row![
                    column![
                        tag(tr!("RINNOVO APP")).color(CYAN),
                        text(&target.app)
                            .font(bold())
                            .wrapping(text::Wrapping::Glyph),
                        text(tr!(
                            "{}  ·  {}  ·  Team {}",
                            self.signing.method.label(),
                            target.phone,
                            target.team
                        ))
                        .size(14)
                        .color(DIM)
                    ]
                    .width(Fill)
                    .spacing(4),
                    action(tr!("Annulla rinnovo"), Some(Msg::Cancel), false)
                ]
                .spacing(10)
                .align_y(Center),
            ));
        }
        body = body.push(self.package_input(size, compact));
        if self.renewal.is_none() {
            let inset: f32 = if compact || short { 12. } else { 18. };
            body = body.push(
                container(
                    row![
                        self.signing_setup(compact),
                        rule::vertical(1).style(divider),
                        self.usb_setup(compact)
                    ]
                    .height(iced::Length::Shrink)
                    .spacing(inset),
                )
                .padding([
                    if short || self.file.is_some() {
                        8.
                    } else {
                        14.
                    },
                    inset,
                ])
                .style(panel),
            );
        }
        if let Some(p) = &self.file
            && (p.rights.enabled() || self.signing.method != Method::Original)
        {
            body = body.push(self.package_options(p));
        }
        let center = scrollable(body.padding(iced::padding::horizontal(padding))).height(Fill);
        let content = column![
            container(self.header(!compact)).padding(iced::padding::horizontal(padding)),
            center,
            container(self.delivery()).padding(iced::padding::horizontal(padding))
        ]
        .spacing(gap)
        .padding(iced::padding::vertical(if short { 10 } else { 16 }))
        .max_width(980)
        .height(Fill);
        container(content).center_x(Fill).into()
    }

    fn signing_setup(&self, compact: bool) -> El<'_> {
        let team = tooltip(
            action(
                "Personal Team",
                (!self.scanning).then_some(Msg::Personal),
                false,
            )
            .padding([6, 8])
            .style(quiet_action),
            hint(tr!("App ID, dispositivi, scadenze e rinnovo")),
            tooltip::Position::Top,
        )
        .style(panel)
        .gap(5);
        let method = self.signing.method;
        let select = button(
            row![
                text(if compact {
                    tr!("Metodo…")
                } else {
                    tr!("Metodo di firma…")
                })
                .size(14)
                .width(Fill),
                text(method.label()).font(bold()).size(15),
                text("›").size(20).line_height(1.)
            ]
            .spacing(8)
            .align_y(Center),
        )
        .on_press(Msg::Signing)
        .padding([8, 12])
        .style(action_style(false));
        let mut form = column![setup_header(&SHIELD, tr!("Firma"), team.into()), select]
            .width(Fill)
            .spacing(if self.file.is_some() { 6 } else { 9 });
        if method == Method::Apple {
            if let Some(email) = &self.account {
                form = form
                    .push(text(email).size(14).wrapping(text::Wrapping::Glyph))
                    .push(
                        row![
                            action(tr!("Certificati"), Some(Msg::Certificates), false)
                                .padding([6, 10]),
                            action(tr!("Disconnetti"), Some(Msg::Logout), false)
                                .padding([6, 10])
                                .style(quiet_action)
                        ]
                        .spacing(6)
                        .wrap(),
                    );
            } else {
                form = form.push(
                    row![
                        hint(if self.loading_account {
                            tr!("Lettura sessione…")
                        } else {
                            tr!("Accesso richiesto")
                        })
                        .width(Fill),
                        action(
                            tr!("Accedi"),
                            (!self.loading_account).then_some(Msg::Login),
                            self.file.is_some()
                        )
                        .padding([7, 14])
                    ]
                    .align_y(Center)
                    .spacing(6),
                );
            }
        } else if method.local() {
            if let Some(cert) = &self.signing.cert {
                form = form.push(
                    text(cert.to_string_lossy())
                        .size(14)
                        .color(DIM)
                        .wrapping(text::Wrapping::WordOrGlyph),
                );
            }
            form = form
                .push(text(tr!("Profili selezionati · {}", self.signing.profiles.len())).size(14));
        } else {
            form = form.push(
                hint(method.description()).color(if method == Method::Adhoc { WARN } else { DIM }),
            );
        }
        form.into()
    }

    fn usb_setup(&self, compact: bool) -> El<'_> {
        let refresh = tooltip(
            action(
                tr!("Aggiorna"),
                (!self.scanning).then_some(Msg::Refresh),
                false,
            )
            .padding([6, 8])
            .style(quiet_action),
            hint(if self.wifi {
                "Wi-Fi (F5)"
            } else {
                tr!("Cerca dispositivi USB (F5)")
            }),
            tooltip::Position::Top,
        )
        .style(panel)
        .gap(5);
        let device: El = if !self.phones.is_empty() {
            selection(self.phones.as_slice(), self.selected.clone(), Msg::Select)
                .placeholder(tr!("Scegli dispositivo"))
                .width(Fill)
                .padding([9, 12])
                .style(selection_style)
                .text_size(14)
                .into()
        } else {
            hint(if self.scanning {
                tr!("Attendi la fine della ricerca.")
            } else if self.wifi {
                self.usb_error
                    .as_deref()
                    .unwrap_or("Pair over USB first, enable Wi-Fi sync and refresh.")
            } else {
                self.usb_error.as_deref().unwrap_or(tr!(
                    "Collega e sblocca l’iPhone. Autorizza il PC e premi Aggiorna."
                ))
            })
            .wrapping(text::Wrapping::WordOrGlyph)
            .into()
        };
        column![
            setup_header(
                &PHONE,
                if self.wifi {
                    "Wi-Fi"
                } else if compact {
                    "USB"
                } else {
                    tr!("Dispositivo USB")
                },
                refresh.into()
            ),
            iced::widget::checkbox(self.wifi)
                .label("Wi-Fi")
                .on_toggle_maybe((!self.scanning && self.renewal.is_none()).then_some(Msg::Wifi)),
            self.usb_status(),
            device
        ]
        .spacing(10)
        .width(Fill)
        .into()
    }

    fn package_input(&self, size: iced::Size, compact: bool) -> El<'_> {
        let browse = tooltip(
            action(
                if self.file.is_some() {
                    tr!("Cambia")
                } else {
                    tr!("Sfoglia IPA…")
                },
                Some(Msg::Browse),
                self.file.is_none(),
            )
            .padding(if compact { [8, 12] } else { [10, 17] }),
            hint(tr!("Apri un’IPA (Ctrl+O)")),
            tooltip::Position::Top,
        )
        .style(panel)
        .gap(6);
        let build = action(tr!("Compila progetto"), Some(Msg::ChooseProject), false);
        let content: El = if let Some(p) = &self.file {
            column![
                row![
                    package_identity(p),
                    browse,
                    action(tr!("Rimuovi"), Some(Msg::Clear), false)
                        .padding([8, 10])
                        .style(quiet_action)
                ]
                .spacing(10)
                .align_y(Center),
                row![
                    column![
                        text(p.path.to_string_lossy())
                            .size(14)
                            .color(DIM)
                            .wrapping(text::Wrapping::WordOrGlyph),
                        tag(format!("SHA-256   {}…", hex::encode(&p.digest[..12])))
                            .wrapping(text::Wrapping::Glyph)
                    ]
                    .spacing(2)
                    .width(Fill),
                    build.padding([7, 12])
                ]
                .align_y(Center)
                .spacing(8)
            ]
            .spacing(4)
            .padding([8, 16])
            .into()
        } else {
            let short = size.height < 520.;
            let inset = if short { 10. } else { 20. };
            let artwork =
                ((size.height - 330.) * 0.65).clamp(88., if compact { 112. } else { 220. });
            row![
                column![
                    column![
                        heading(if self.hover {
                            tr!("Rilascia il file qui")
                        } else {
                            tr!("Apri un’IPA")
                        })
                        .size(if compact { 24 } else { 28 }),
                        text(tr!("Trascina qui un’IPA o un progetto."))
                            .size(15)
                            .color(DIM)
                    ]
                    .spacing(4),
                    row![
                        browse,
                        build.padding(if compact { [8, 12] } else { [10, 17] })
                    ]
                    .spacing(10)
                ]
                .width(Fill)
                .spacing(if short { 12 } else { 18 }),
                image(&*PACKAGE)
                    .height(artwork)
                    .width((size.width * 0.32).min(348.))
            ]
            .spacing(8)
            .padding([inset, if compact { 16. } else { 26. }])
            .align_y(Center)
            .into()
        };
        let hover = self.hover;
        let gradient = iced::gradient::Linear::new(iced::Degrees(110.))
            .add_stop(0., color!(0x152338))
            .add_stop(
                1.,
                if hover {
                    color!(0x16465b)
                } else {
                    color!(0x112e43)
                },
            );
        container(content)
            .width(Fill)
            .style(move |_| container::Style {
                background: Some(iced::Gradient::Linear(gradient).into()),
                border: Border::default()
                    .color(if hover { CYAN } else { color!(0x2d506a) })
                    .rounded(12)
                    .width(if hover { 2 } else { 1 }),
                ..Default::default()
            })
            .into()
    }

    fn package_options<'a>(&'a self, p: &'a crate::Preview) -> El<'a> {
        let method = self.signing.method;
        let mut permissions = column![].spacing(3).width(Fill);
        if p.rights.enabled() {
            let present = |name, enabled| {
                if enabled {
                    info(name, tr!("Presente"), GREEN)
                } else {
                    info(name, tr!("Assente"), DIM)
                }
            };
            let groups = if p.rights.groups.is_empty() {
                info("App Groups", tr!("Assenti"), DIM)
            } else {
                info("App Groups", tr!("Presenti"), GREEN)
            };
            permissions = permissions
                .push(
                    text(tr!("Permessi di app ed estensioni"))
                        .size(14)
                        .font(bold()),
                )
                .push(row![
                    present("HealthKit", p.rights.health),
                    groups,
                    present(tr!("Multicast"), p.rights.multicast)
                ]);
        } else {
            permissions = permissions.push(hint(tr!(
                "Nessuna richiesta di HealthKit, App Groups o multicast."
            )));
        }
        let mut summary = row![permissions].spacing(12).align_y(Center);
        if method != Method::Original {
            let count = self.advanced.change_count();
            let caption = if count == 0 {
                hint(tr!("Valori originali"))
            } else {
                text(tr!("Modifiche · {count}",)).size(14).color(CYAN)
            };
            summary = summary.push(
                column![
                    action(tr!("Opzioni avanzate"), Some(Msg::Advanced), false).padding([8, 12]),
                    caption
                ]
                .align_x(Center)
                .spacing(4),
            );
        }
        let mut rows = column![summary].spacing(5);
        if !p.rights.additional.is_empty() {
            rows = rows.push(
                text(
                    p.rights
                        .additional
                        .keys()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                        .join("  ·  "),
                )
                .size(13)
                .wrapping(text::Wrapping::WordOrGlyph)
                .color(DIM),
            );
        }
        if p.rights.multicast && method.provisioned() {
            rows = rows.push(
                checkbox(self.allow)
                    .label(tr!(
                        "Consenti firma senza multicast (rilevamento LAN limitato)"
                    ))
                    .text_size(14)
                    .on_toggle(Msg::Allow),
            );
        }
        container(rows)
            .width(Fill)
            .padding([8, 14])
            .style(panel)
            .into()
    }

    fn delivery(&self) -> El<'_> {
        let install = self.can_install();
        let export = self.can_export();
        let original = self.signing.method == Method::Original;
        let status = if self.file.is_none() {
            if self.renewal.is_some() {
                tr!("Apri l’IPA dell’app o compila il progetto per rinnovarla.")
            } else if self.selected.is_some() {
                tr!("Apri un’IPA o compila un progetto per continuare.")
            } else {
                tr!("Puoi esportare un’IPA anche senza collegare l’iPhone.")
            }
        } else if !self.ready() {
            if self.renewal.is_some() {
                tr!("Annulla il rinnovo e accedi con Apple ID nella Home.")
            } else if self.loading_account {
                tr!("Verifica della sessione Apple in corso…")
            } else {
                tr!("Accedi con Apple ID per firmare.")
            }
        } else if self.renewal.is_some() {
            if install {
                tr!("Controlla i dati prima di confermare la reinstallazione.")
            } else {
                tr!(
                    "Verifica che l’IPA corrisponda all’app e che sia selezionato lo stesso iPhone."
                )
            }
        } else if self.wifi && (self.scanning || !install) {
            "Wi-Fi · Select a paired device for installation."
        } else if self.scanning {
            tr!("Ricerca USB in corso. Puoi già salvare l’IPA sul PC.")
        } else if !install {
            if original {
                tr!("Puoi copiare l’IPA. Per installarla, seleziona un dispositivo USB.")
            } else {
                tr!("Puoi esportare l’IPA. Per installarla, seleziona un dispositivo USB.")
            }
        } else if original {
            tr!("Pronto per la copia o l’installazione.")
        } else {
            tr!("Pronto per la firma.")
        };
        let notice = if self.error.is_some() && self.file.is_some() {
            hint(tr!(
                "Controlla l’errore. Resta selezionata l’IPA in anteprima."
            ))
            .color(WARN)
        } else {
            hint(status).color(if install { GREEN } else { DIM })
        };
        let mut actions = row![].spacing(12);
        if self.renewal.is_none() {
            actions = actions.push(
                action(
                    if original {
                        tr!("Copia IPA")
                    } else {
                        tr!("Esporta IPA firmata")
                    },
                    export.then_some(Msg::Export),
                    export && !install,
                )
                .width(Fill),
            );
        }
        let label = if self.renewal.is_some() {
            tr!("Firma e reinstalla…")
        } else if original {
            tr!("Installa IPA")
        } else {
            tr!("Firma e installa")
        };
        column![
            rule::horizontal(1).style(divider),
            notice,
            actions.push(action(label, install.then_some(Msg::Install), true).width(Fill))
        ]
        .spacing(10)
        .into()
    }
}
