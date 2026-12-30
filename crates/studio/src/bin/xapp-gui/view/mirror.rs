use super::*;
use iced::widget::column;

impl App {
    pub(super) fn screen_view<'a>(&'a self, p: &'a Monitor) -> El<'a> {
        use crate::{
            input::Viewport,
            screen::{Event as S, message},
        };
        use iced::widget::{mouse_area, pin, responsive, stack};
        let s = &p.screen;
        let online = s.frame.is_some();
        let tool = |label: &'static str, msg: Option<Msg>, accent| {
            action(label, msg, accent).padding([6, 9])
        };
        let icon = |glyph: &'static str, label: &'static str, msg: Option<Msg>, position| {
            tooltip(
                button(
                    text(glyph)
                        .font(ICON_FONT)
                        .size(if glyph.is_ascii() && glyph.len() > 1 {
                            13
                        } else {
                            18
                        })
                        .line_height(1.0),
                )
                .padding(8)
                .style(action_style(false))
                .on_press_maybe(msg),
                text(label).size(14),
                position,
            )
            .style(panel)
            .gap(5)
        };
        let top = |glyph, label, msg| icon(glyph, label, msg, tooltip::Position::Bottom);
        let (video, hint) = if let Some(elapsed) = s.recording() {
            let secs = elapsed.as_secs();
            (
                button(text(format!("■ {:02}:{:02}", secs / 60, secs % 60)).size(14))
                    .style(destructive)
                    .on_press(message(S::Finish)),
                tr!("Ferma e salva il video"),
            )
        } else if s.saving() {
            (
                button(text("MOV…").size(14)).style(action_style(false)),
                tr!("Salvataggio…"),
            )
        } else {
            (
                button(
                    text("REC")
                        .size(14)
                        .color(if s.can_record() { RED } else { DIM }),
                )
                .style(action_style(false))
                .on_press_maybe(s.can_record().then_some(message(S::Record))),
                tr!("Registra video MOV (senza audio)"),
            )
        };
        let bar = row![
            (!p.fullscreen).then(|| back_arrow(true)),
            tag(if online { "● CoreDevice" } else { "USB" }).color(if online {
                GREEN
            } else {
                DIM
            }),
            space::horizontal(),
            s.saved.as_ref().map(|saved| tooltip(
                tag("✓").color(GREEN),
                text(saved).size(14),
                tooltip::Position::Bottom
            )
            .style(panel)),
            top(
                symbol("\u{E722}", "PNG"),
                tr!("Salva screenshot PNG"),
                s.can_save().then_some(message(S::Save))
            ),
            tooltip(
                video.padding([7, 9]),
                text(hint).size(14),
                tooltip::Position::Bottom
            )
            .style(panel)
            .gap(5),
            if s.active() {
                top(
                    symbol("\u{E71A}", "■"),
                    tr!("Ferma cattura"),
                    Some(message(S::Stop)),
                )
            } else {
                top(
                    symbol("\u{E768}", "▶"),
                    tr!("Avvia cattura"),
                    Some(message(S::Start)),
                )
            },
            if p.fullscreen {
                top(
                    symbol("\u{E73F}", "▣"),
                    tr!("Ripristina finestra"),
                    Some(Msg::Fullscreen),
                )
            } else {
                top(
                    symbol("\u{E740}", "□"),
                    tr!("Schermo intero"),
                    Some(Msg::Fullscreen),
                )
            }
        ]
        .spacing(5)
        .align_y(Center);
        let mut body = column![bar].spacing(6);
        if let Some(error) = &self.error {
            body = body.push(row![
                text(error).width(Fill).size(13).color(RED),
                tool(tr!("Chiudi"), Some(Msg::Dismiss), false)
            ]);
        }
        let display: El = if let Some(frame) = &s.frame {
            responsive(move |size| {
                let view = Viewport::fit(size, frame.width, frame.height);
                let image = image(frame.image.clone())
                    .width(view.size.width)
                    .height(view.size.height);
                let mut layers = stack![container(image).center_x(Fill).center_y(Fill)].clip(true);
                let mut interaction = iced::mouse::Interaction::None;
                if let Some(cursor) = s.cursor {
                    let active = s.activation_point().is_some();
                    let ring =
                        container(space::horizontal())
                            .width(22)
                            .height(22)
                            .style(move |_| container::Style {
                                background: Some(
                                    if active { CYAN } else { DIM }.scale_alpha(0.55).into(),
                                ),
                                border: Border::default().rounded(11).width(2).color(if active {
                                    CYAN
                                } else {
                                    Color::WHITE
                                }),
                                shadow: iced::Shadow {
                                    color: Color::BLACK,
                                    blur_radius: 4.,
                                    ..Default::default()
                                },
                                ..Default::default()
                            });
                    layers = layers.push(
                        pin(ring)
                            .x(cursor.position.x - 11.)
                            .y(cursor.position.y - 11.),
                    );
                    interaction = iced::mouse::Interaction::Hidden;
                }
                let area = mouse_area(layers)
                    .interaction(interaction)
                    .on_move(move |point| message(S::Move(view.pointer(point))))
                    .on_scroll(|delta| message(S::Scroll(delta)))
                    .on_press(message(S::Down))
                    .on_release(message(S::Up))
                    .on_exit(message(S::Move(None)));
                area.into()
            })
            .into()
        } else {
            let status = if !s.active() {
                tr!("Cattura interrotta").into()
            } else if s.connection.is_empty() {
                tr!("Connessione USB…").into()
            } else {
                tr!("{}\nRiprovo fra 3 secondi…", s.connection)
            };
            container(text(status).size(14).color(DIM))
                .center_x(Fill)
                .center_y(Fill)
                .into()
        };
        if s.frame.as_ref().is_some_and(|f| f.source.indigo) {
            let key = |glyph, label, name| {
                icon(
                    glyph,
                    label,
                    Some(message(S::Button(name))),
                    tooltip::Position::Right,
                )
            };
            let controls = column![
                key(symbol("\u{E80F}", "⌂"), tr!("Home"), "home"),
                key(symbol("\u{E72E}", tr!("Lock")), tr!("Blocca"), "lock"),
                key(
                    symbol("\u{E993}", "−"),
                    tr!("Abbassa volume"),
                    "volume-down"
                ),
                key(symbol("\u{E995}", "+"), tr!("Alza volume"), "volume-up"),
                key(symbol("\u{E74F}", tr!("Mute")), tr!("Muto"), "mute"),
                key(symbol("\u{E720}", "Siri"), "Siri", "siri")
            ]
            .align_x(Center)
            .spacing(5);
            body = body.push(
                row![controls, display]
                    .spacing(6)
                    .align_y(Center)
                    .height(Fill),
            );
        } else {
            body = body.push(display);
        }
        if let Some(frame) = &s.frame {
            let fps = s
                .fps
                .map(|v| format!("{v:.1}"))
                .unwrap_or_else(|| "–".into());
            let (mode, reason) = s
                .mouse_status
                .as_ref()
                .map(|status| status.label())
                .unwrap_or((tr!("Solo video"), tr!("Universal HID non disponibile.")));
            let present = |available| {
                if available {
                    tr!("presente")
                } else {
                    tr!("assente")
                }
            };
            let d = &frame.source;
            let info = tr!(
                "HEVC via USB · tempo locale dopo la decodifica\nUniversal HID {} · Indigo HID {}",
                present(d.hid),
                present(d.indigo)
            );
            let services = format!(
                "{} × {} px · {info}\n{}",
                frame.width, frame.height, s.notice
            );
            body = body.push(
                row![
                    tooltip(
                        tag(mode).color(CYAN),
                        text(format!("{reason}\n{services}")).size(14),
                        tooltip::Position::Top
                    )
                    .style(panel),
                    space::horizontal(),
                    tag(format!("{fps} FPS  ·  {} ms", s.latency))
                ]
                .align_y(Center),
            );
        }
        body.height(Fill).into()
    }
}
