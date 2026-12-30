use super::*;
use iced::widget::column;

pub(super) fn explorer(b: &crate::explorer::Browser) -> El<'_> {
    use crate::explorer::{CopyAction, Event};
    use xapp_signer::commands::device::debug::files::{self, Access};
    let idle = b.pending.is_none();
    let msg = |e| idle.then_some(Msg::FileEvent(e));
    let root = match b.access {
        Some(Access::System) => tr!("Sistema"),
        Some(Access::Media) => tr!("Media"),
        None => "iPhone",
    };
    let mut crumbs = row![
        button(text(root).size(14))
            .style(button::text)
            .on_press_maybe(msg(Event::Open("/".into())))
    ]
    .align_y(Center);
    let mut at = String::new();
    for part in b.path.split('/').filter(|s| !s.is_empty()) {
        at = files::child(&at, part);
        crumbs = crumbs.push(text("›").color(DIM)).push(
            button(text(part).size(14))
                .style(button::text)
                .on_press_maybe(msg(Event::Open(at.clone()))),
        );
    }
    let selected = b.selected.and_then(|i| b.entries.get(i));
    let ready = idle && b.access.is_some();
    let copy = |a| Msg::FileEvent(Event::Copy(a));
    let import: El = if ready {
        selection(
            &[CopyAction::Files, CopyAction::Folders],
            None::<CopyAction>,
            copy,
        )
        .style(selection_style)
        .placeholder(tr!("Importa"))
        .text_size(15)
        .padding([7, 10])
        .into()
    } else {
        action(tr!("Importa"), None, false).padding([7, 10]).into()
    };
    let view_button = |preview: bool, label: &'static str| {
        let active = b.preview == preview;
        let ink = if !idle {
            DIM
        } else if active {
            BG
        } else {
            INK
        };
        let block = |w: u32, h: u32| {
            container(space::horizontal().width(w).height(h))
                .style(move |_| container::background(ink))
        };
        let icon = if preview {
            let pair = || row![block(7, 7), block(7, 7)].spacing(2);
            column![pair(), pair()].spacing(2)
        } else {
            let line = || row![block(3, 3), block(11, 3)].spacing(2);
            column![line(), line(), line()].spacing(3)
        };
        tooltip(
            button(container(icon).center_y(16))
                .padding(9)
                .on_press_maybe(msg(Event::Preview(preview)))
                .style(action_style(active)),
            text(label).size(14),
            tooltip::Position::Bottom,
        )
        .style(panel)
        .gap(6)
    };
    let toolbar = row![
        scrollable(crumbs).horizontal().anchor_right().width(Fill),
        import,
        action(
            tr!("Esporta"),
            (ready && selected.is_some_and(|e| e.transferable())).then(|| copy(CopyAction::Export)),
            true
        )
        .padding([7, 10]),
        text_input(tr!("Cerca nella cartella"), &b.filter)
            .style(input_style)
            .on_input_maybe(idle.then_some(|s| Msg::FileEvent(Event::Filter(s))))
            .size(14)
            .width(150)
            .padding(8),
        view_button(false, tr!("Lista")),
        view_button(true, tr!("Anteprima")),
    ]
    .spacing(6)
    .align_y(Center);
    let mut body = column![toolbar].spacing(8);
    if let Some(e) = &b.issue {
        body = body.push(text(e).size(14).color(WARN));
    }
    let entries = b.filtered();
    let header = row![
        space::horizontal().width(30),
        tag(tr!("NOME")).width(Fill),
        tag(tr!("MODIFICA · UTC")).width(134),
        tag(tr!("DIMENSIONE")).width(98)
    ]
    .padding([5, 12])
    .spacing(8);
    let mut list = column![].spacing(1);
    let mut grid = row![].spacing(10);
    for &(i, entry) in &entries {
        let folder = entry.folder();
        let w = if b.preview { 54. } else { 19. };
        let icon = image(if folder { &*FOLDER } else { &*FILE }).width(w);
        let (date, size) = match &entry.info {
            Ok(info) => {
                let size = match info.st_ifmt.as_str() {
                    "S_IFREG" if info.size >= 1048576 => {
                        format!("{:.1} MiB", info.size as f64 / 1048576.)
                    }
                    "S_IFREG" if info.size >= 1024 => {
                        format!("{:.1} KiB", info.size as f64 / 1024.)
                    }
                    "S_IFREG" => format!("{} B", info.size),
                    "S_IFDIR" => tr!("Cartella").into(),
                    "S_IFLNK" => tr!("Link").into(),
                    _ => tr!("Speciale").into(),
                };
                (info.modified.format("%d/%m/%Y %H:%M").to_string(), size)
            }
            Err(_) => ("—".into(), tr!("Errore").into()),
        };
        let active = b.selected == Some(i);
        let select = checkbox(active)
            .size(16)
            .on_toggle_maybe(idle.then_some(move |_| Msg::FileEvent(Event::Select(i))));
        let line: El = if b.preview {
            let picture: El = match b.images.get(&i) {
                Some(Ok(handle)) => image(handle.clone()).width(122).height(84).into(),
                Some(Err(error)) => tooltip(
                    icon,
                    text(tr!("Anteprima non disponibile · {error}",)).size(13),
                    tooltip::Position::Bottom,
                )
                .style(panel)
                .into(),
                None => icon.into(),
            };
            column![
                container(picture).center_x(Fill).center_y(84),
                text(&entry.name).size(14).width(Fill).align_x(Center)
            ]
            .spacing(5)
            .into()
        } else {
            row![
                icon,
                text(&entry.name).size(15).width(Fill),
                text(date).size(13).width(134).color(DIM),
                text(size.clone()).size(13).width(98).color(DIM)
            ]
            .spacing(8)
            .align_y(Center)
            .into()
        };
        let click = if folder {
            Event::Open(files::child(&b.path, &entry.name))
        } else {
            Event::Select(i)
        };
        let item = button(line)
            .width(Fill)
            .padding([7, 4])
            .on_press_maybe(msg(click))
            .style(move |_, state| button::Style {
                background: Some(
                    if active {
                        color!(0x184257)
                    } else if state == button::Status::Hovered {
                        color!(0x20364a)
                    } else if i % 2 == 0 {
                        SURFACE
                    } else {
                        color!(0x101b2a)
                    }
                    .into(),
                ),
                text_color: if active { CYAN } else { INK },
                ..Default::default()
            });
        if b.preview {
            grid = grid.push(
                column![
                    item,
                    row![select, text(size).size(12).color(DIM)]
                        .spacing(6)
                        .align_y(Center)
                ]
                .width(142)
                .spacing(4),
            );
        } else {
            list = list.push(
                row![select, item]
                    .spacing(8)
                    .align_y(Center)
                    .padding([0, 5]),
            );
        }
    }
    if entries.is_empty() && idle && b.access.is_some() {
        list = list.push(hint(if b.filter.is_empty() {
            tr!("Cartella vuota")
        } else {
            tr!("Nessun risultato")
        }));
    }
    let status = if b.copying {
        tr!("Copia USB in corso…").into()
    } else if !idle {
        tr!("Lettura da iPhone…").into()
    } else if let Some(e) = selected {
        match &e.info {
            Err(err) => format!("{} · {err}", e.name),
            Ok(info) => match &info.st_link_target {
                Some(t) => format!("{} → {t}", e.name),
                None => tr!("{} · {} byte", e.name, info.size),
            },
        }
    } else if let Some(s) = &b.status {
        s.clone()
    } else {
        tr!(
            "{} elementi · Seleziona una casella per esportare",
            entries.len()
        )
    };
    if b.preview {
        if !entries.is_empty() {
            list = list.push(grid.wrap());
        }
    } else {
        body = body.push(header);
    }
    body.push(scrollable(list.width(Fill)).height(Fill))
        .push(text(status).size(14).color(DIM).width(Fill))
        .height(Fill)
        .into()
}
