use super::*;
use iced::widget::column;

impl App {
    pub(super) fn device_tools(panel: &Monitor) -> El<'_> {
        let idle = panel.idle();
        let command = |a| idle.then_some(Msg::Debug(Event::Command(a)));
        if panel.tool == Tool::Mirror {
            return tile(
                column![
                    heading(tr!("Mirroring iPhone")),
                    tag(panel.phone.to_string()).color(CYAN),
                    hint(if idle {
                        tr!(
                            "Verifica il pairing e l’immagine di sviluppo tramite l’icona a catena."
                        )
                    } else {
                        tr!("Verifica della connessione USB…")
                    })
                ]
                .spacing(12),
            );
        }
        let refresh = tooltip(
            button(
                text(symbol("\u{E72C}", "↻"))
                    .font(ICON_FONT)
                    .size(17)
                    .line_height(1.0),
            )
            .padding(9)
            .style(action_style(false))
            .on_press_maybe(command(Action::CheckConnection)),
            text(tr!("Aggiorna stato")).size(14),
            tooltip::Position::Bottom,
        )
        .style(self::panel)
        .gap(5);
        let mut header = row![
            column![
                heading(tr!("Stato dispositivo")),
                tag(panel.phone.to_string()).color(CYAN)
            ]
            .spacing(4)
            .width(Fill)
        ]
        .spacing(12)
        .align_y(Center);
        if let Some(version) = &panel.version {
            header = header.push(tag(format!("iOS {version}")));
        }
        let mut form = column![header.push(refresh)].spacing(10);
        if panel.version.is_some() {
            form = form.push(device_row(
                symbol("\u{E71B}", "✓"),
                tr!("Associazione USB"),
                tr!("Associato"),
                GREEN,
            ));
        }
        if panel.pending.is_some() {
            form = form.push(hint(device_status(panel)));
        } else if panel.version.is_none() {
            form = form.push(
                row![
                    text(device_status(panel)).size(15).width(Fill),
                    action(tr!("Associa"), command(Action::Pair), true)
                ]
                .spacing(8)
                .align_y(Center),
            );
        }
        if let Some(data) = &panel.preparation {
            if let Some(mode) = &data.developer {
                form = form.push(device_check(
                    symbol("\u{E943}", "<>"),
                    tr!("Modalità sviluppatore"),
                    mode,
                    tr!("Attiva"),
                    tr!("Disattiva"),
                ));
                if mode != &Ok(true) {
                    form = form.push(hint(tr!("Apri Impostazioni → Privacy e sicurezza → Modalità sviluppatore. Attivala, conferma sull’iPhone e ripeti la verifica dopo il riavvio.")))
                        .push(action(tr!("Mostra opzione su iPhone"), command(Action::Reveal), false));
                }
            }
            form = form.push(
                if panel.modern() && panel.ddi.busy.is_some() && panel.ddi.device.is_none() {
                    device_row(
                        symbol("\u{E958}", "▤"),
                        tr!("Immagine di sviluppo"),
                        tr!("In corso…"),
                        DIM,
                    )
                } else {
                    device_check(
                        symbol("\u{E958}", "▤"),
                        tr!("Immagine di sviluppo"),
                        &data.image,
                        tr!("Montata"),
                        tr!("Non montata"),
                    )
                },
            );
            if panel.modern() || panel.ios26() {
                form = form.push(ddi_controls(panel));
            }
            if !panel.modern()
                && !panel.ios26()
                && data.image == Ok(false)
                && !matches!(data.developer, Some(Ok(false)))
            {
                form = form.push(hint(if data.core.is_some(){
                    tr!("Scegli un’immagine Apple compatibile (.dmg) con .dmg.trustcache e BuildManifest.plist nella stessa cartella. La personalizzazione può inviare ad Apple gli identificativi hardware dell’iPhone.")
                }else{
                    tr!("Scegli un’immagine Apple compatibile (.dmg) con il file .dmg.signature nella stessa cartella.")
                })).push(action(tr!("Scegli e monta immagine…"),idle.then_some(Msg::Debug(Event::PickImage)),true));
            }
        }
        tile(form)
    }

    pub(super) fn app_debug(panel: &Monitor, id: iced::window::Id, expand: bool) -> El<'_> {
        let idle = panel.idle();
        let msg = move |event| Msg::Console(id, crate::console::Event::Debug(event));
        let command = |a| idle.then_some(msg(Event::Command(a)));
        let mut controls = row![text(device_status(panel)).size(15).width(Fill)]
            .spacing(8)
            .align_y(Center);
        if panel.version.is_some() {
            controls = controls
                .push(action(tr!("Servizi"), command(Action::Prepare), false))
                .push(action(tr!("Profili USB"), command(Action::Profiles), false));
        } else if idle {
            controls = controls.push(action(tr!("Riprova"), command(Action::Inspect), false));
        }
        let mut form = column![controls].spacing(12);
        if let Some(data) = &panel.preparation {
            if let Some(core) = &data.core {
                form = form.push(service_check(tr!("CoreDevice · servizio app"), core));
            }
            form = form
                .push(service_check(
                    tr!("Instruments disponibile"),
                    &data.instruments,
                ))
                .push(
                    text(tr!(
                        "Orientamento   ·   {}",
                        data.orientation
                            .as_ref()
                            .map_or_else(|e| e.as_str(), |v| *v)
                    ))
                    .size(15),
                );
        }
        if let Some(list) = &panel.profiles {
            form = form.push(tag(tr!(
                "PROFILI USB  ·  {} leggibili  /  {} non leggibili",
                list.items.len(),
                list.unreadable
            )));
            if !list.items.is_empty() {
                form = form.push(
                    selection(list.items.as_slice(), panel.profile.clone(), move |p| {
                        msg(Event::SelectProfile(p))
                    })
                    .style(selection_style)
                    .placeholder(tr!("Seleziona un profilo · App ID e scadenza UTC"))
                    .width(Fill)
                    .text_size(14),
                );
            }
            if let Some(p) = &panel.profile {
                form = form.push(text(format!("UUID   ·   {}", p.uuid)).size(14));
                if !list.can_remove(p) {
                    form = form.push(hint(tr!("Rimozione disabilitata. L’elenco contiene profili illeggibili o UUID ambigui.")));
                } else if panel.confirming {
                    form = form
                        .push(
                            text(tr!(
                                "La rimozione può impedire l’avvio delle app associate. Confermi?"
                            ))
                            .color(WARN),
                        )
                        .push(
                            row![
                                action(
                                    tr!("Annulla"),
                                    Some(msg(Event::ConfirmRemoval(false))),
                                    false
                                ),
                                action(
                                    tr!("Conferma rimozione"),
                                    command(Action::Remove(p.clone())),
                                    true
                                )
                                .style(destructive)
                            ]
                            .spacing(8),
                        );
                } else {
                    form = form.push(action(
                        tr!("Rimuovi…"),
                        Some(msg(Event::ConfirmRemoval(true))),
                        false,
                    ));
                }
            }
        }
        if panel.profiles.is_some() || panel.preparation.is_some() {
            form = form.push(action(
                tr!("Torna al debug"),
                idle.then_some(msg(Event::CloseTools)),
                false,
            ));
            return tile(form);
        }
        if let Some(version) = &panel.version {
            form = form.push(tag(tr!(
                "iOS {version}  /  APP UTENTE  ·  {}",
                panel.apps.len()
            )));
            if panel.apps.is_empty() {
                form = form.push(hint(tr!("Nessuna app utente disponibile sul dispositivo.")));
            } else if idle {
                form = form.push(
                    selection(panel.apps.as_slice(), panel.selected.clone(), move |app| {
                        msg(Event::Select(app))
                    })
                    .style(selection_style)
                    .placeholder(tr!("Seleziona l’app da controllare"))
                    .width(Fill)
                    .text_size(15),
                );
            } else if let Some(app) = &panel.selected {
                form = form.push(text(&app.id).size(15));
            }
        }
        if panel.selected.is_some() {
            let state = match panel.process {
                None => tag(tr!("Stato da verificare")),
                Some(None) => tag(tr!("Non in esecuzione")),
                Some(Some(pid)) => tag(tr!("In esecuzione  ·  PID {pid}",)).color(GREEN),
            };
            let pid = panel.process.flatten();
            if panel.read_only {
                form=form.push(text(tr!("Solo stato e log. Per avviare o arrestare l’app verifica la modalità sviluppatore e l’immagine di sviluppo iOS.")).size(14).color(WARN));
            }
            let mut info = row![].spacing(10).align_y(Center);
            match &panel.icon {
                Some(Ok(icon)) => info = info.push(image(icon.clone()).width(36).height(36)),
                Some(Err(e)) => {
                    info = info.push(tooltip(
                        tag(tr!("Icona assente")),
                        text(e),
                        tooltip::Position::Top,
                    ))
                }
                None => {}
            }
            form = form.push(info.push(state).push(space::horizontal()).push(action(
                if panel.options {
                    tr!("Azzera opzioni")
                } else {
                    tr!("Opzioni di avvio")
                },
                idle.then_some(msg(Event::Options)),
                false,
            )));
            if panel.options {
                form = form.push(text_input(tr!("Argomenti · --nome \"Mario Rossi\""),&panel.args)
                    .style(input_style).on_input_maybe(idle.then_some(move |s|msg(Event::Args(s)))).padding(8))
                    .push(text_input(tr!("Ambiente · CHIAVE=valore ALTRA=\"due parole\""),&panel.env)
                    .style(input_style).on_input_maybe(idle.then_some(move |s|msg(Event::Env(s)))).padding(8))
                    .push(hint(tr!("Usa spazi tra i valori. Non inserire segreti. Le opzioni si applicano al prossimo avvio dell’app selezionata.")));
            }
            form = form
                .push(
                    row![
                        action(tr!("Stato"), command(Action::Status), false).width(Fill),
                        action(
                            tr!("Avvia"),
                            command(Action::Launch).filter(|_| pid.is_none() && !panel.read_only),
                            true
                        )
                        .width(Fill),
                        action(
                            tr!("Arresta"),
                            pid.filter(|_| !panel.read_only)
                                .and_then(|pid| command(Action::Stop(pid))),
                            false
                        )
                        .width(Fill)
                    ]
                    .spacing(8),
                )
                .push(
                    row![
                        text(tr!("Log USB")).font(bold()).size(17),
                        if panel.streaming() {
                            tag(tr!("● IN ASCOLTO")).color(GREEN)
                        } else {
                            tag(tr!("FERMO"))
                        },
                        tag(format!("{} / {}", panel.lines.len(), Monitor::LOG_LIMIT)).width(Fill),
                        action(
                            if panel.streaming() {
                                tr!("Ferma log")
                            } else {
                                tr!("Avvia log")
                            },
                            (panel.streaming() || idle).then_some(msg(Event::Toggle)),
                            false
                        ),
                        action(
                            tr!("Pulisci"),
                            (!panel.lines.is_empty()).then_some(msg(Event::Clear)),
                            false
                        )
                    ]
                    .spacing(8)
                    .align_y(Center),
                );
            form = form.push(usb_logs(panel, expand));
            form = form.push(hint(tr!(
                "I log restano in memoria e possono contenere dati personali."
            )));
        }
        tile(form)
    }
}
fn device_row(
    glyph: &'static str,
    label: &'static str,
    value: impl Into<String>,
    color: Color,
) -> El<'static> {
    let badge = container(text(value.into()).size(14).font(bold()).color(color))
        .padding([4, 10])
        .style(move |_| container::Style {
            background: Some(color.scale_alpha(0.10).into()),
            border: Border::default().rounded(12),
            ..Default::default()
        });
    container(
        row![
            text(glyph)
                .font(ICON_FONT)
                .size(17)
                .color(DIM)
                .width(22)
                .center(),
            text(label).size(15).width(Fill),
            badge
        ]
        .spacing(10)
        .align_y(Center),
    )
    .width(Fill)
    .padding([8, 12])
    .style(|_| container::Style {
        background: Some(BG.scale_alpha(0.55).into()),
        border: Border::default().rounded(8),
        ..Default::default()
    })
    .into()
}

fn device_check(
    glyph: &'static str,
    label: &'static str,
    check: &Result<bool, String>,
    yes: &str,
    no: &str,
) -> El<'static> {
    match check {
        Ok(true) => device_row(glyph, label, yes, GREEN),
        Ok(false) => device_row(glyph, label, no, WARN),
        Err(e) => column![
            device_row(glyph, label, tr!("Non verificato"), WARN),
            text(e.clone()).size(14).color(WARN)
        ]
        .spacing(4)
        .into(),
    }
}
fn ddi_controls(panel: &Monitor) -> El<'_> {
    use crate::monitor::ddi::Event as Ddi;
    let state = &panel.ddi;
    let msg = |e| Msg::Debug(Event::Ddi(e));
    let idle = panel.idle();
    let mut form = column![tag(tr!("IMMAGINE DI SVILUPPO"))].spacing(6);
    let pc = match &state.local {
        Some(v) => (tr!("DDI {v} verificata",), GREEN),
        None if state.busy.is_some() => (tr!("Verifica in corso…").into(), DIM),
        None => (tr!("Nessuna DDI verificata").into(), DIM),
    };
    form = form.push(device_row(
        symbol("\u{E7F8}", "▤"),
        tr!("Sul PC"),
        pc.0,
        pc.1,
    ));
    if panel.modern() {
        let phone = match &state.device {
            Some(d) => match &d.version {
                Some(v) => (tr!("DDI {v} installata",), GREEN),
                None => (tr!("Non installata").into(), DIM),
            },
            None if state.busy.is_some() => (tr!("In corso…").into(), DIM),
            None => (tr!("Non verificata").into(), WARN),
        };
        form = form.push(device_row(
            symbol("\u{E8EA}", "▯"),
            tr!("Su iPhone"),
            phone.0,
            phone.1,
        ));
    }
    if let Some(issue) = &state.issue {
        form = form.push(text(issue.as_str()).size(14).color(WARN));
    }
    if let Some(status) = &state.busy {
        form = form.push(hint(status));
        if state.cancel.is_some() {
            form = form.push(action(
                tr!("Annulla estrazione"),
                Some(msg(Ddi::Cancel)),
                false,
            ));
        }
    } else if let Some(version) = &state.confirm {
        form=form.push(text(tr!("Rimuovere la DDI {version} da {}? Il debug e il mirroring potrebbero interrompersi.",panel.phone)).size(15).color(WARN))
            .push(row![action(tr!("Annulla"),Some(msg(Ddi::Ask(None))),false),
                action(tr!("Conferma rimozione"),Some(msg(Ddi::Confirm(version.clone()))),true).style(destructive)].spacing(8));
    } else if let Some(version) = state.device.as_ref().and_then(|d| d.version.as_ref()) {
        form = form.push(action(
            tr!("Rimuovi DDI da iPhone…"),
            idle.then(|| msg(Ddi::Ask(Some(version.clone())))),
            false,
        ));
    } else if !panel
        .preparation
        .as_ref()
        .is_some_and(|p| p.image == Ok(true))
    {
        form = form.push(hint(
                tr!("La DDI verrà installata automaticamente. La firma può inviare ad Apple gli identificativi hardware dell’iPhone."),
            ))
            .push(action(
                tr!("Avvia"),
                (idle && panel.can_start_ddi()).then(|| msg(Ddi::Start)),
                true,
            ));
    }
    form.into()
}

fn service_check<'a>(label: &str, result: &Result<bool, String>) -> iced::widget::Text<'a> {
    let (value, color) = match result {
        Ok(true) => (tr!("Sì").to_owned(), GREEN),
        Ok(false) => (tr!("No").to_owned(), WARN),
        Err(e) => (tr!("Non verificato · {e}",), WARN),
    };
    text(format!("{label}   ·   {value}")).size(15).color(color)
}

fn device_status(panel: &Monitor) -> &'static str {
    match &panel.pending {
        Some(Action::Prepare) => tr!("Verifica dei servizi di sviluppo…"),
        Some(Action::Reveal) => tr!("Richiesta a iOS e verifica della modalità sviluppatore…"),
        Some(Action::Mount(_)) => {
            tr!("Montaggio e controllo immagine… Mantieni il cavo collegato.")
        }
        Some(Action::Profiles) => tr!("Lettura profili di provisioning…"),
        Some(Action::Remove(_)) => tr!("Rimozione e verifica del profilo…"),
        Some(Action::CheckConnection) => tr!("Verifica dell’associazione…"),
        Some(Action::Inspect) => tr!("Verifica dell’associazione e lettura delle app…"),
        Some(Action::Pair) => tr!("Sblocca l’iPhone e tocca Autorizza. Attendo la conferma…"),
        Some(Action::Status) => tr!("Controllo del processo…"),
        Some(Action::Launch | Action::LaunchWith(..)) => tr!("Avvio in corso…"),
        Some(Action::Stop(_)) => tr!("Verifica dell’arresto…"),
        None if panel.version.is_none() => {
            tr!("Associazione non verificata. Autorizza solo un PC attendibile.")
        }
        None => tr!("Sessione USB verificata"),
    }
}

pub(super) fn usb_logs(panel: &Monitor, expand: bool) -> El<'_> {
    let console: El = if !panel.lines.is_empty() {
        let lines = column(
            panel
                .lines
                .iter()
                .enumerate()
                .map(|(i, line)| log_entry(line, i % 2 == 1)),
        );
        scrollable(lines.width(Fill))
            .height(if expand { Fill } else { 228.into() })
            .anchor_bottom()
            .into()
    } else {
        container(hint(if panel.streaming() {
            tr!("In ascolto dei messaggi del processo selezionato…")
        } else {
            tr!("Puoi avviare i log prima di aprire l’app sull’iPhone.")
        }))
        .center_x(Fill)
        .center_y(if expand { Fill } else { 80.into() })
        .into()
    };
    container(console)
        .width(Fill)
        .padding(5)
        .style(|theme| self::panel(theme).background(BG))
        .into()
}
