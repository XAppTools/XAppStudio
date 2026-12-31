use super::*;
use iced::widget::column;

impl App {
    pub(super) fn settings_view(&self) -> El<'_> {
        column![
            tile(
                column![
                    text(tr!("Lingua")).font(bold()),
                    selection(
                        xapp_signer::i18n::Language::ALL.as_slice(),
                        Some(xapp_signer::i18n::current()),
                        Msg::Language
                    )
                    .width(260)
                    .padding(10),
                    hint(tr!(
                        "La scelta si applica subito e ai prossimi comandi della CLI."
                    )),
                ]
                .spacing(14)
            ),
            self.release_settings(),
            self.automatic_renewals(),
            self.developer.view(),
        ]
        .spacing(14)
        .into()
    }
    pub(super) fn release_status(&self) -> String {
        use crate::updates::State;
        match &self.updates {
            State::Idle => tr!("Controllo automatico ogni 24 ore su GitHub Releases.").into(),
            State::Checking => tr!("Ricerca aggiornamenti…").into(),
            State::Current => tr!("XAppStudio è aggiornato.").into(),
            State::Available(pkg) => tr!("Aggiornamento disponibile · {}", pkg.tag),
            State::Downloading(n) => tr!("Download · {}%", n),
            State::Ready(pkg, _) => tr!("Pacchetto verificato · {}", pkg.tag),
            State::Installing => tr!("Aggiornamento in corso…").into(),
            State::Installed(path) if std::env::var_os("APPIMAGE").is_none() => {
                tr!("Apri la nuova AppImage in {}", path.display())
            }
            State::Installed(_) => tr!("Aggiornamento completato. Riapri XAppStudio.").into(),
            State::Failed(reason) => tr!("Aggiornamento non riuscito. {}", reason),
        }
    }

    fn release_settings(&self) -> El<'_> {
        use crate::updates::{Event as U, State};
        let mut body = column![
            text(format!(
                "{} · v{}",
                tr!("Aggiornamenti di XAppStudio"),
                xapp_signer::VERSION
            ))
            .font(bold()),
            text(self.release_status()).size(14).color(
                if matches!(self.updates, State::Failed(_)) {
                    RED
                } else {
                    DIM
                }
            ),
        ]
        .spacing(10);
        match self.updates {
            State::Checking | State::Installing | State::Installed(_) => {}
            State::Downloading(n) => body = body.push(progress_bar(0.0..=100.0, n as f32)),
            _ => {
                let mut actions = row![].spacing(8);
                if matches!(self.updates, State::Available(_)) {
                    actions = actions.push(action(
                        tr!("Scarica aggiornamento"),
                        Some(Msg::Update(U::Download)),
                        true,
                    ));
                } else if matches!(self.updates, State::Ready(..)) {
                    let label = if cfg!(windows) {
                        tr!("Installa e riavvia")
                    } else if std::env::var_os("APPIMAGE").is_some() {
                        tr!("Aggiorna AppImage")
                    } else {
                        tr!("Prepara AppImage")
                    };
                    actions = actions.push(action(
                        label,
                        (!self.schedules.busy).then_some(Msg::Update(U::Install)),
                        true,
                    ));
                }
                body = body.push(actions.push(action(
                    tr!("Verifica ora"),
                    Some(Msg::Update(U::Check)),
                    false,
                )));
            }
        }
        tile(body)
    }

    fn automatic_renewals(&self) -> El<'_> {
        use crate::schedules::{Change, Event};
        let panel = &self.schedules;
        let mut body = column![
            tag(tr!("RINNOVO AUTOMATICO")),
            hint(tr!("Ogni 6 giorni alle 19 con Apple ID. Lascia l’IPA nel percorso indicato e collega l’iPhone via USB.")),
            cfg!(target_os = "linux").then(|| hint(tr!("Serve systemd per l’utente corrente. Mantieni il programma nello stesso percorso.")))
        ].spacing(10);
        if panel.busy {
            return tile(body.push(hint(tr!("Aggiornamento dei rinnovi…"))));
        }
        if let Some(error) = &panel.error {
            body = body.push(text(error).color(RED).size(14));
        }
        match &panel.pending {
            Some(Change::Add {
                ipa,
                phone,
                logon,
                multicast,
            }) => {
                body = body.push(text(ipa.display().to_string()))
                    .push(text(format!("{phone}  ·  Apple ID")))
                    .push(hint(tr!("Il rinnovo usa la sessione Apple selezionata al momento della firma e il file presente in questo percorso.")))
                    .push(checkbox(*logon).label(if cfg!(windows) { tr!("Controlla i rinnovi all’accesso a Windows") } else { tr!("Controlla i rinnovi all’avvio della sessione utente") }).on_toggle(|v| Msg::Schedule(Event::Logon(v))))
                    .push(hint(tr!("In background, senza aprire l’app. Dal sesto giorno riprova all’accesso e alle 19 finché il rinnovo riesce.")));
                if *multicast {
                    body = body.push(text(tr!("Consenti la firma senza multicast.")).color(WARN));
                }
            }
            Some(Change::Remove(name)) => {
                if let Some(item) = panel.items.iter().flatten().find(|i| i.name == *name) {
                    body = body
                        .push(text(tr!("Eliminare il rinnovo automatico?")).font(bold()))
                        .push(text(item.ipa.display().to_string()))
                        .push(text(crate::Phone(item.device.clone()).to_string()))
                        .push(hint(tr!(
                            "L’app, i profili e il file IPA restano invariati."
                        )));
                }
            }
            None => {
                if !self.can_schedule() {
                    body = body.push(hint(tr!("Per attivarlo, accedi con Apple ID nella Home, seleziona l’iPhone e apri un’IPA o compila il progetto.")));
                }
                body = body.push(
                    row![
                        action(
                            tr!("Attiva…"),
                            self.can_schedule().then_some(Msg::Schedule(Event::Add)),
                            true
                        ),
                        action(
                            if panel.items.is_some() {
                                tr!("Aggiorna elenco")
                            } else {
                                tr!("Mostra rinnovi")
                            },
                            Some(Msg::Schedule(Event::Refresh)),
                            false
                        )
                    ]
                    .spacing(8),
                );
                if let Some(items) = &panel.items {
                    if items.is_empty() {
                        body = body.push(hint(tr!("Nessun rinnovo pianificato per questa copia.")));
                    }
                    for item in items {
                        let status = if !item.enabled {
                            tr!("Disattivato").to_owned()
                        } else if item.next.is_empty() {
                            tr!("Data non disponibile").to_owned()
                        } else {
                            tr!("Prossimo rinnovo · {}", item.next)
                        };
                        let mut details = column![
                            text(item.ipa.display().to_string()).font(bold()),
                            text(format!(
                                "{}  ·  {status}",
                                crate::Phone(item.device.clone())
                            ))
                            .size(14),
                            hint(if item.logon {
                                tr!("Controllo all’accesso attivo")
                            } else {
                                tr!("Solo orario pianificato")
                            })
                        ]
                        .width(Fill)
                        .spacing(5);
                        // SCHED_S_TASK_HAS_NOT_RUN and SCHED_S_TASK_RUNNING are normal states.
                        if !matches!(item.result, 0 | 0x41303 | 0x41301) {
                            details = details.push(
                                text(tr!("Ultimo controllo · codice {}", item.result))
                                    .color(WARN)
                                    .size(14),
                            );
                        }
                        body = body.push(
                            row![
                                details,
                                action(
                                    tr!("Elimina…"),
                                    Some(Msg::Schedule(Event::Remove(item.name.clone()))),
                                    false
                                )
                            ]
                            .spacing(8)
                            .align_y(Center),
                        );
                    }
                }
                return tile(body);
            }
        }
        let confirm = Some(Msg::Schedule(Event::Confirm));
        let confirm = if matches!(panel.pending, Some(Change::Add { .. })) {
            action(tr!("Conferma attivazione"), confirm, true)
        } else {
            action(tr!("Conferma eliminazione"), confirm, true).style(destructive)
        };
        tile(
            body.push(
                row![
                    action(tr!("Annulla"), Some(Msg::Schedule(Event::Cancel)), false),
                    confirm
                ]
                .spacing(8),
            ),
        )
    }
}
