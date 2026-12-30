use super::*;
use iced::widget::column;

impl App {
    pub(super) fn personal<'a>(
        &'a self,
        inventory: Option<&'a crate::Inventory>,
        paths: &[std::path::PathBuf],
    ) -> El<'a> {
        let local = !paths.is_empty();
        let limits = row![
            info("APP ID", tr!("10 · 7 giorni"), CYAN),
            info(tr!("DISPOSITIVI"), tr!("3 · 7 giorni"), CYAN),
            info(tr!("APP PER DISPOSITIVO"), "3", CYAN)
        ]
        .spacing(22);
        let mut body = column![
            tile(column![tag(tr!("LIMITI DELL’ACCOUNT GRATUITO")),limits,
                hint(tr!("I profili durano 7 giorni dall’emissione. Prima della scadenza procurati nuovi profili, firma di nuovo l’app e reinstallala.")),
                hint(tr!("Apple gestisce le registrazioni gratuite in Xcode. Qui puoi controllare i dati disponibili sul PC e sull’iPhone senza accedere ad Apple."))
            ].spacing(10)),
        ].spacing(14);
        let mut sources = column![tag(tr!("PROFILI DI PROVISIONING"))].spacing(10);
        if let Some(phone) = &self.selected {
            sources = sources.push(text(phone.to_string()));
        } else {
            sources = sources.push(hint(tr!("Per leggere le app installate, collega e sblocca l’iPhone. Selezionalo nella schermata principale.")));
        }
        sources = sources.push(
            row![
                action(
                    tr!("Apri profili…"),
                    Some(Msg::Pick(Input::Profiles)),
                    false
                ),
                if self.selected.is_some() {
                    action(tr!("Leggi iPhone"), Some(Msg::ReadPhone), false)
                } else {
                    action(tr!("Cerca iPhone"), Some(Msg::Refresh), false)
                }
            ]
            .spacing(8),
        );
        if !self.signing.profiles.is_empty() {
            sources = sources.push(action(
                tr!("Controlla i profili di firma"),
                Some(Msg::Files(Input::Profiles, self.signing.profiles.clone())),
                false,
            ));
        }
        body = body.push(tile(sources));
        if let Some(data) = inventory {
            body = body.push(tag(if data.usb {tr!("DATI IPHONE")} else {tr!("FILE LOCALI")}))
                .push(hint(tr!("I conteggi includono i profili non scaduti al momento della lettura, anche di team a pagamento. Apple può avere altre registrazioni. L’abbinamento delle app usa il bundle ID.")));
            if data.unreadable > 0 {
                body =
                    body.push(text(tr!("Profili non leggibili: {}", data.unreadable)).color(WARN));
            }
            if data.teams.is_empty() {
                body = body.push(hint(tr!("Nessun profilo leggibile.")));
            }
            let now = std::time::SystemTime::now();
            for (id, team) in &data.teams {
                let mut details = column![
                    tag(tr!("TEAM  /  {id}",)).color(CYAN),
                    text(tr!(
                        "App ID attivi  {}    ·    Dispositivi nei profili attivi  {}",
                        team.active_ids.len(),
                        team.devices.len()
                    ))
                ]
                .spacing(10);
                if data.usb {
                    details = details.push(text(tr!(
                        "App installate con ID corrispondente  {}",
                        team.installed.len()
                    )));
                }
                for entries in team.profiles.chunk_by(|a, b| a.app == b.app) {
                    let first = &entries[0];
                    details = details.push(text(&first.app).font(bold()));
                    if team.installed.contains(&first.app) {
                        details = details.push(
                            row![
                                tag(tr!("APP INSTALLATA")),
                                space::horizontal(),
                                action(
                                    tr!("Rinnova…"),
                                    Some(Msg::Renew(id.clone(), first.app.clone())),
                                    true
                                )
                            ]
                            .align_y(Center),
                        );
                        if entries.len() > 1 {
                            details=details.push(hint(tr!("Più profili per questa app. La lettura USB non identifica quello in uso.")));
                        }
                    }
                    let shared = entries.iter().all(|e| {
                        e.certificates == first.certificates
                            && e.covers_device == first.covers_device
                    });
                    for (index, entry) in entries.iter().enumerate() {
                        let (status, color) = match entry.expires.duration_since(now) {
                            Ok(t) if !t.is_zero() => {
                                let hours = t.as_secs().div_ceil(3600);
                                (
                                    tr!("Scade entro {hours} h",),
                                    if hours <= 24 { WARN } else { GREEN },
                                )
                            }
                            _ => (tr!("Scaduto").into(), RED),
                        };
                        let expiry = text(format!(
                            "{status}  ·  {}",
                            plist::Date::from(entry.expires).to_xml_format()
                        ))
                        .color(color)
                        .size(14);
                        if data.usb {
                            let mut line = column![expiry].spacing(4).width(Fill);
                            if let Some(profile) = &entry.profile {
                                line = line.push(tag(format!("UUID  {}", profile.uuid)));
                            } else {
                                line = line.push(hint(tr!("UUID assente o non valido.")));
                            }
                            let remove = entry
                                .profile
                                .as_ref()
                                .filter(|_| data.unreadable == 0)
                                .map(|p| Msg::RemoveProfile(p.clone()));
                            details = details.push(
                                row![line, action(tr!("Elimina…"), remove, false)]
                                    .spacing(8)
                                    .align_y(Center),
                            );
                        } else {
                            details = details.push(expiry);
                        }
                        if shared && index + 1 < entries.len() {
                            continue;
                        }
                        if let Some(covered) = entry.covers_device {
                            details = details.push(if covered {
                                tag(tr!("IPHONE INCLUSO")).color(GREEN)
                            } else {
                                tag(tr!("IPHONE ESCLUSO")).color(WARN)
                            });
                        }
                        for cert in &entry.certificates {
                            details =
                                details.push(tag(tr!("Certificato SHA-256  ·  {}…", &cert[..16])));
                        }
                    }
                }
                body = body.push(tile(details));
            }
            if local && data.usable_for_signing(now) {
                body = body.push(
                    row![
                        action(
                            tr!("Usa con P12…"),
                            Some(Msg::UseProfiles(Method::P12)),
                            true
                        ),
                        action(
                            tr!("Usa con PEM…"),
                            Some(Msg::UseProfiles(Method::Pem)),
                            false
                        )
                    ]
                    .spacing(8),
                );
            } else if local {
                body = body.push(text(tr!("Scegli un solo team e un profilo non scaduto con certificato per ciascun App ID.")).color(WARN));
            }
        }
        let mut renew = column![
            tag(tr!("RINNOVO MANUALE")),
            hint(tr!("Prima configura la firma PEM o P12 nella Home con i profili aggiornati per l’app e ogni estensione. Poi apri l’IPA o ricompila il progetto.")),
            row![
                action(tr!("Apri IPA…"), Some(Msg::Browse), false),
                action(tr!("Compila progetto"), Some(Msg::ChooseProject), false)
            ]
            .spacing(8)
        ]
        .spacing(10);
        if let Some(file) = &self.file {
            renew = renew.push(text(format!(
                "{} · {}",
                file.id,
                self.signing.method.label()
            )));
            if self.signing.method.local() {
                if !self.can_renew() {
                    renew=renew.push(hint(tr!("Seleziona l’iPhone e premi Controlla i profili di firma. Serve un profilo per ogni ID dell’IPA e ciascuno deve includere l’iPhone.")));
                }
                renew = renew.push(action(
                    tr!("Firma e reinstalla…"),
                    self.can_renew().then_some(Msg::Install),
                    true,
                ));
            }
        }
        body.push(tile(renew)).into()
    }
}
