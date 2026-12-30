use super::*;
use iced::widget::column;

fn diagnostic<'a>(
    id: iced::window::Id,
    label: &'a str,
    value: impl Into<std::borrow::Cow<'a, str>>,
    color: Color,
) -> El<'a> {
    let value = value.into();
    let field = column![
        tag(label),
        text(value.clone())
            .font(bold())
            .size(15)
            .color(color)
            .wrapping(text::Wrapping::Glyph)
    ]
    .spacing(4)
    .padding(iced::padding::right(26));
    let copy = button(text(symbol("\u{e8c8}", "⧉")).font(ICON_FONT).size(13))
        .padding(4)
        .style(|_, status| button::Style {
            text_color: match status {
                button::Status::Hovered => INK,
                button::Status::Pressed => GREEN,
                _ => CYAN,
            },
            ..Default::default()
        })
        .on_press_with(move || {
            Msg::Console(id, crate::console::Event::CopyValue(value.to_string()))
        });
    container(iced::widget::hover(
        field,
        container(copy).align_right(Fill).align_bottom(Fill),
    ))
    .width(Fill)
    .into()
}

fn advanced_grid<'a>(
    id: iced::window::Id,
    c: &'a crate::console::Console,
    data: &'a xapp_signer::commands::device::debug::Diagnostics,
) -> El<'a> {
    // A successful details read requires both a USB match and a paired session.
    let (usb, pairing, color) = match &c.details {
        Some(Ok(_)) => (tr!("Connesso"), tr!("Verificato"), GREEN),
        Some(Err(_)) => (tr!("N/D"), tr!("N/D"), WARN),
        None => (tr!("Verifica…"), tr!("Verifica…"), DIM),
    };
    let mut grid = column![
        row![
            diagnostic(id, "USB", usb, color),
            diagnostic(id, tr!("PAIRING"), pairing, color),
            diagnostic(
                id,
                tr!("PROCESSI ATTIVI"),
                data.processes
                    .as_ref()
                    .map(|p| p.len().to_string())
                    .unwrap_or_else(|_| tr!("N/D").into()),
                INK
            ),
        ]
        .spacing(12),
        diagnostic(id, "UDID", c.debug.phone.0.as_str(), INK),
    ]
    .spacing(12);
    let d = match &c.details {
        Some(Ok(d)) => d,
        Some(Err(e)) => return grid.push(text(e).size(14).color(WARN)).into(),
        None => {
            return grid
                .push(hint(tr!("Lettura dei dettagli avanzati…")))
                .into();
        }
    };
    let bytes = |n: Option<u64>| n.map(|v| format!("{:.2} GB", v as f64 / 1e9));
    let percent = |n: Option<f64>| n.map(|v| format!("{v:.1} %"));
    let fields = [
        [
            (tr!("NOME"), d.name.clone()),
            (tr!("MODELLO COMMERCIALE"), d.product.clone()),
            (tr!("HARDWARE"), d.hardware.clone()),
        ],
        [
            (tr!("BUILD iOS"), d.build.clone()),
            (tr!("ARCHITETTURA CPU"), d.architecture.clone()),
            (tr!("APP INSTALLATE"), d.apps.map(|n| n.to_string())),
        ],
        [
            (tr!("BATTERIA"), d.battery.map(|n| format!("{n} %"))),
            (
                tr!("RICARICA"),
                d.charging.map(|b| {
                    if b {
                        tr!("In carica")
                    } else {
                        tr!("Non in carica")
                    }
                    .to_owned()
                }),
            ),
            (
                tr!("TEMPO ATTIVO"),
                d.performance.active.map(|time| {
                    let secs = time.as_secs();
                    tr!(
                        "{} g {:02} h {:02} min",
                        secs / 86400,
                        secs / 3600 % 24,
                        secs / 60 % 60
                    )
                }),
            ),
        ],
        [
            (tr!("SPAZIO TOTALE"), bytes(d.total)),
            (tr!("DISPONIBILE"), bytes(d.available)),
            (tr!("UTILIZZATO"), bytes(d.used())),
        ],
    ];
    for fields in fields {
        grid = grid.push(
            row(fields.into_iter().map(|(label, value)| match value {
                Some(s) => diagnostic(id, label, s, INK),
                None => diagnostic(id, label, tr!("N/D"), DIM),
            }))
            .spacing(12),
        );
    }
    grid.push(
        row![
            diagnostic(
                id,
                tr!("UTILIZZO CPU"),
                percent(d.performance.cpu).unwrap_or_else(|| tr!("N/D").into()),
                INK
            ),
            diagnostic(
                id,
                tr!("RAM IN USO"),
                percent(d.performance.ram).unwrap_or_else(|| tr!("N/D").into()),
                INK
            ),
            hint(tr!("N/D indica un dato non disponibile.")).width(Fill)
        ]
        .spacing(12),
    )
    .into()
}

pub(super) fn console_view(
    id: iced::window::Id,
    c: &crate::console::Console,
    height: f32,
) -> El<'_> {
    use crate::console::{Event as C, Tab};
    let processes_tab = c.tab == Tab::Processes;
    let msg = move |e| Msg::Console(id, e);
    let mut body = column![
        row![
            column![
                heading(tr!("Diagnostica iOS")),
                tag(c.debug.phone.to_string()).color(CYAN)
            ]
            .spacing(4)
            .width(Fill),
            (c.tab != Tab::Debug).then(|| action(
                if c.loading {
                    tr!("Aggiorno…")
                } else {
                    tr!("Aggiorna")
                },
                (!c.loading && !c.reading_details).then(|| msg(C::Refresh)),
                false
            )),
            (c.tab != Tab::Debug).then(|| action(
                if c.expanded {
                    tr!("Riduci dettagli")
                } else {
                    tr!("Dettagli avanzati")
                },
                c.info.is_some().then(|| msg(C::Expand)),
                false
            ))
        ]
        .spacing(8)
        .align_y(Center),
    ]
    .spacing(14);
    if c.tab != Tab::Debug
        && let Some(info_data) = &c.info
    {
        let (mode, color) = match &info_data.developer {
            Ok(true) => (tr!("Attiva"), GREEN),
            Ok(false) => (tr!("Disattivata"), INK),
            Err(_) => (tr!("Non disponibile"), WARN),
        };
        let mut summary = column![
            row![
                diagnostic(id, tr!("MODELLO"), info_data.model.as_str(), INK),
                diagnostic(id, "iOS", info_data.version.as_str(), INK),
                diagnostic(id, tr!("MODALITÀ SVILUPPATORE"), mode, color),
            ]
            .spacing(12)
        ]
        .spacing(6);
        if let Err(e) = &info_data.developer {
            summary = summary.push(text(e).size(13).color(WARN));
        }
        if c.expanded {
            summary = summary.push(advanced_grid(id, c, info_data)).spacing(12);
        }
        let max_height = (height - 365.0).max(90.0);
        body = body.push(
            container(scrollable(tile(summary)))
                .max_height(max_height)
                .width(Fill),
        );
    }
    if c.tab != Tab::Debug
        && let Some(e) = &c.failure
    {
        body = body.push(text(e).size(14).color(RED));
    }
    let tabs = row![
        action(
            tr!("Syslog"),
            Some(msg(C::Tab(Tab::Syslog))),
            c.tab == Tab::Syslog
        ),
        action(
            tr!("Processi"),
            Some(msg(C::Tab(Tab::Processes))),
            processes_tab
        ),
        action(
            tr!("Debug app"),
            Some(msg(C::Tab(Tab::Debug))),
            c.tab == Tab::Debug
        ),
        space::horizontal(),
        tag(if c.streaming() {
            tr!("●  IN ASCOLTO")
        } else {
            tr!("SYSLOG FERMO")
        })
        .color(if c.streaming() { GREEN } else { DIM })
    ]
    .spacing(8)
    .align_y(Center);
    body = body.push(tabs);
    if c.tab == Tab::Debug {
        if let Some(e) = &c.debug_error {
            body = body.push(text(e).size(14).color(RED));
        }
        let expand = height >= 840.
            && c.debug_error.is_none()
            && c.debug.selected.is_some()
            && !c.debug.options
            && c.debug.profiles.is_none()
            && c.debug.preparation.is_none();
        let debug = App::app_debug(&c.debug, id, expand);
        body = if expand {
            body.push(debug)
        } else {
            body.push(scrollable(debug).height(Fill))
        };
        return container(body).padding(22).width(Fill).height(Fill).into();
    }
    if let Some(e) = &c.log_error {
        body = body.push(text(e).size(14).color(RED));
    }
    if processes_tab && let Some(Err(e)) = c.info.as_ref().map(|d| &d.processes) {
        body = body.push(text(e).size(14).color(WARN));
    }
    let logs = c.visible_logs();
    let has_logs = !processes_tab && logs.len() > 0;
    if !processes_tab {
        let filter = |label: &'static str, level: Option<Level>| {
            let selected = c.level_selected(level);
            let ink = level_color(level);
            button(text(label).size(14).font(bold()))
                .padding([7, 9])
                .on_press(msg(C::Filter(level)))
                .style(move |_, state| {
                    let highlight =
                        matches!(state, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: Some(
                            if selected {
                                ink
                            } else if highlight {
                                color!(0x253448)
                            } else {
                                SURFACE
                            }
                            .into(),
                        ),
                        text_color: if selected { BG } else { ink },
                        border: Border::default()
                            .color(if selected || highlight { ink } else { EDGE })
                            .width(1)
                            .rounded(7),
                        ..Default::default()
                    }
                })
        };
        body = body.push(
            row![
                filter(tr!("Tutti"), None),
                filter(tr!("Debug"), Some(Level::Debug)),
                filter(tr!("Info"), Some(Level::Info)),
                filter(tr!("Warning"), Some(Level::Warning)),
                filter(tr!("Error"), Some(Level::Error)),
                space::horizontal(),
                action(
                    if c.streaming() {
                        tr!("Ferma")
                    } else {
                        tr!("Avvia syslog")
                    },
                    Some(msg(C::Toggle)),
                    false
                )
                .padding([9, 12]),
                action(
                    if c.exporting {
                        tr!("Salvataggio…")
                    } else {
                        tr!("Esporta…")
                    },
                    (has_logs && !c.exporting).then(|| msg(C::Export)),
                    false
                )
                .padding([9, 12])
            ]
            .spacing(7)
            .align_y(Center),
        );
        if let Some(result) = &c.saved {
            body = body.push(match result {
                Ok(path) => text(path).size(13).color(GREEN),
                Err(message) => text(message).size(13).color(RED),
            });
        }
    }
    let count = if processes_tab {
        c.info
            .as_ref()
            .and_then(|d| d.processes.as_ref().ok())
            .map_or(0, Vec::len)
    } else {
        c.log_count()
    };
    body = body.push(
        row![
            text_input(
                if processes_tab {
                    tr!("Filtra per PID o processo")
                } else {
                    tr!("Filtra per testo, processo o PID")
                },
                c.query()
            )
            .style(input_style)
            .on_input(move |s| msg(C::Search(s)))
            .size(15)
            .padding(10),
            tag(if processes_tab {
                tr!("{count} processi",)
            } else {
                tr!("{} / {count} messaggi", logs.len())
            }),
            (!processes_tab).then(|| action(
                tr!("Pulisci"),
                (count > 0).then(|| msg(C::Clear)),
                false
            ))
        ]
        .spacing(12)
        .align_y(Center),
    );
    let processes = if processes_tab {
        c.visible_processes()
    } else {
        String::new()
    };
    let content: El = if processes.is_empty() && !has_logs {
        hint(if count > 0 {
            tr!("Nessuna corrispondenza.")
        } else if processes_tab {
            tr!("Nessun processo disponibile.")
        } else if c.streaming() {
            tr!("In attesa dei messaggi iOS…")
        } else {
            tr!("Premi Avvia syslog per leggere i messaggi di sistema del dispositivo.")
        })
        .into()
    } else if processes_tab {
        scrollable(text(processes).font(MONO_FONT).size(14).width(Fill))
            .height(Fill)
            .into()
    } else {
        let entries = column(logs.map(|(level, line)| {
            tag(line)
                .size(14)
                .color(level_color(level))
                .width(Fill)
                .into()
        }))
        .width(Fill)
        .spacing(5);
        let follow = c.follow_tail;
        let logs = scrollable(entries)
            .id(c.log_id.clone())
            .height(Fill)
            .on_scroll(move |viewport| {
                let offset = viewport.absolute_offset().y;
                let opposite = viewport.absolute_offset_reversed().y;
                let (from_top, from_bottom) = if follow {
                    (opposite, offset)
                } else {
                    (offset, opposite)
                };
                msg(C::Scrolled {
                    from_top,
                    from_bottom,
                })
            });
        if follow {
            logs.anchor_bottom()
        } else {
            logs.anchor_top()
        }
        .into()
    };
    let footer = if processes_tab {
        tr!("PID e nome del processo all’ultimo aggiornamento.")
    } else {
        tr!("Esporta solo i messaggi visibili. I log possono contenere dati personali.")
    };
    body = body
        .push(
            container(content)
                .padding(14)
                .width(Fill)
                .height(Fill)
                .style(panel),
        )
        .push(hint(footer));
    container(body).padding(22).width(Fill).height(Fill).into()
}
