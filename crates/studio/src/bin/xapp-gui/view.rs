//! Display only state reported by the selected IPA, Apple session and USB service.
mod account;
pub(super) mod developer;
mod devices;
mod files;
mod home;
mod mirror;
mod personal;
mod project;
mod settings;
mod signing;
mod terminal;

use files::explorer;
use terminal::console_view;

use super::console::{Level, log_parts};
use super::monitor::{Action, Event, Monitor, Tool};
use super::{Advanced, App, Component, Edit, Input, MARK, Method, Msg, Page, Phase, Signing};
use gui::selection;
use iced::{
    Border, Center, Color, Element, Fill, Font, Theme, color, font,
    widget::{
        button, checkbox, column, container, image, pick_list, progress_bar, row, rule, scrollable,
        space, text, text_input, tooltip,
    },
};
use std::sync::LazyLock;
use xapp_signer::auth::TwoFactorMethod;
use xapp_signer::tr;

pub(super) const UI_FONT: Font = if cfg!(windows) {
    Font::with_name("Segoe UI")
} else {
    Font::DEFAULT
};
const MONO_FONT: Font = if cfg!(windows) {
    Font::with_name("Consolas")
} else {
    Font::MONOSPACE
};
const ICON_FONT: Font = if cfg!(windows) {
    Font::with_name("Segoe MDL2 Assets")
} else {
    UI_FONT
};

// MDL2 uses private code points. Other fonts need standard symbols or short labels.
fn symbol(mdl2: &'static str, standard: &'static str) -> &'static str {
    if cfg!(windows) { mdl2 } else { standard }
}

const BG: Color = color!(0x0c111c);
const NAV_PADDING: u16 = 14;
const SURFACE: Color = color!(0x151e2d);
const EDGE: Color = color!(0x2b394d);
const INK: Color = color!(0xf2f6fc);
const DIM: Color = color!(0xa7b7cc);
const CYAN: Color = color!(0x67dcfb);
const GREEN: Color = color!(0x62e3b2);
const WARN: Color = color!(0xffc674);
const RED: Color = color!(0xff929b);
type El<'a> = Element<'a, Msg>;

fn bold() -> Font {
    Font {
        weight: font::Weight::Semibold,
        ..UI_FONT
    }
}
fn tag<'a>(s: impl text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    text(s).font(MONO_FONT).size(13).color(DIM)
}
fn hint(s: &str) -> iced::widget::Text<'_> {
    text(s).color(DIM).size(14)
}
fn panel(_: &Theme) -> container::Style {
    container::Style {
        background: Some(SURFACE.into()),
        border: Border::default().color(EDGE).width(1).rounded(11),
        ..Default::default()
    }
}
fn action(label: &str, msg: Option<Msg>, accent: bool) -> iced::widget::Button<'_, Msg> {
    button(text(label).font(bold()).size(15).align_x(Center))
        .padding([10, 17])
        .on_press_maybe(msg)
        .style(action_style(accent))
}
fn action_style(accent: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, state| {
        let (bg, fg, stroke) = match (accent, state) {
            (_, button::Status::Disabled) => (color!(0x141d2a), color!(0x8697ae), EDGE),
            (true, button::Status::Hovered) => (color!(0x9beaff), BG, CYAN),
            (true, button::Status::Pressed) => (color!(0x3bbcd9), BG, CYAN),
            (true, _) => (CYAN, BG, CYAN),
            (false, button::Status::Hovered) => (color!(0x253b51), INK, color!(0x57839f)),
            (false, button::Status::Pressed) => (BG, INK, EDGE),
            _ => (color!(0x202d40), INK, color!(0x374963)),
        };
        button::Style {
            background: Some(bg.into()),
            text_color: fg,
            border: Border::default().color(stroke).width(1).rounded(8),
            ..Default::default()
        }
    }
}

fn quiet_action(_: &Theme, status: button::Status) -> button::Style {
    let (background, text_color) = match status {
        button::Status::Disabled => (None, color!(0x899bb3)),
        button::Status::Hovered => (Some(color!(0x233d55).into()), INK),
        button::Status::Pressed => (Some(BG.into()), CYAN),
        button::Status::Active => (None, CYAN),
    };
    button::Style {
        background,
        text_color,
        border: Border::default().rounded(7),
        ..Default::default()
    }
}

fn destructive(theme: &Theme, status: button::Status) -> button::Style {
    let mut style = button::danger(theme, status);
    style.border = style.border.rounded(8);
    style
}

fn input_style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let mut style = text_input::default(theme, status);
    style.border = style.border.rounded(8);
    if status != text_input::Status::Disabled {
        style.placeholder = DIM;
    }
    style
}

fn selection_style(theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let mut style = pick_list::default(theme, status);
    style.border = style.border.rounded(8);
    style.placeholder_color = DIM;
    style
}

fn labeled_input<'a>(label: &'a str, field: iced::widget::TextInput<'a, Msg>) -> El<'a> {
    column![
        text(label).size(14).font(bold()),
        field.padding(10).style(input_style)
    ]
    .spacing(5)
    .width(Fill)
    .into()
}

fn package_identity(file: &super::Preview) -> El<'_> {
    row![
        image(file.icon.as_ref().unwrap_or(&PACKAGE))
            .width(50)
            .height(50),
        column![
            text(&file.title)
                .font(bold())
                .size(19)
                .wrapping(text::Wrapping::WordOrGlyph),
            tag(&file.id).color(CYAN).wrapping(text::Wrapping::Glyph)
        ]
        .spacing(3)
        .width(Fill)
    ]
    .spacing(10)
    .align_y(Center)
    .into()
}

fn review_item<'a>(label: &'static str, value: impl text::IntoFragment<'a>) -> El<'a> {
    row![
        hint(label).width(108),
        text(value)
            .size(15)
            .width(Fill)
            .wrapping(text::Wrapping::WordOrGlyph)
    ]
    .spacing(12)
    .into()
}

fn divider(theme: &Theme) -> rule::Style {
    rule::Style {
        color: EDGE,
        ..rule::default(theme)
    }
}

fn heading(s: &str) -> iced::widget::Text<'_> {
    text(s).font(bold()).size(23)
}
fn back<'a>() -> iced::widget::Button<'a, Msg> {
    action(tr!("Annulla"), Some(Msg::Cancel), false)
}
fn back_arrow<'a>(enabled: bool) -> El<'a> {
    tooltip(
        button(
            text("←")
                .size(22)
                .line_height(1.0)
                .width(22)
                .height(22)
                .center(),
        )
        .padding(6)
        .on_press_maybe(enabled.then_some(Msg::Cancel))
        .style(action_style(false)),
        text(tr!("Indietro")).size(14),
        tooltip::Position::Bottom,
    )
    .style(panel)
    .gap(5)
    .into()
}
fn tile<'a>(content: impl Into<El<'a>>) -> El<'a> {
    container(content)
        .width(Fill)
        .padding(18)
        .style(panel)
        .into()
}
fn setup_header<'a>(icon: &'static image::Handle, title: &'static str, control: El<'a>) -> El<'a> {
    row![
        image(icon).width(20),
        text(title).font(bold()).size(17).width(Fill),
        control
    ]
    .align_y(Center)
    .spacing(8)
    .into()
}

fn info<'a>(label: &'a str, value: impl text::IntoFragment<'a>, c: Color) -> El<'a> {
    column![tag(label), text(value).font(bold()).size(15).color(c)]
        .spacing(4)
        .width(Fill)
        .into()
}
fn level_color(level: Option<Level>) -> Color {
    match level {
        Some(Level::Debug) => color!(0xc6a6ff),
        Some(Level::Info) => CYAN,
        Some(Level::Warning) => WARN,
        Some(Level::Error) => RED,
        None => INK,
    }
}

fn log_entry(line: &str, alternate: bool) -> El<'_> {
    let mut entry = column![].spacing(3);
    let mut message = line;
    if let Some((stamp, source, level, body)) = log_parts(line) {
        message = body;
        let color = level_color(Level::parse(level));
        let mut meta = row![].spacing(12).align_y(Center);
        if !stamp.is_empty() {
            meta = meta.push(tag(stamp).color(INK));
        }
        if !level.is_empty() {
            meta = meta.push(tag(level).color(color));
        }
        entry = entry.push(meta.push(tag(source).size(12).width(Fill)));
    }
    container(entry.push(tag(message).size(14).color(INK).width(Fill)))
        .padding([7, 12])
        .style(move |_| container::background(if alternate { color!(0x101b2a) } else { BG }))
        .into()
}

#[test]
fn log_fields_preserve_unstructured_and_multiline_messages() {
    assert_eq!(
        log_parts("Dec  5 12:00:00 phone Demo(UIKitCore)[42] <Warning>: a]: b\nsecond"),
        Some((
            "Dec  5 12:00:00",
            "phone Demo(UIKitCore)[42]",
            "Warning",
            "a]: b\nsecond"
        ))
    );
    assert_eq!(
        log_parts("Demo[42] <data id=1>: è"),
        Some(("", "Demo[42]", "", "<data id=1>: è"))
    );
    assert_eq!(log_parts("messaggio incompleto"), None);
}

// Iced keys its raster cache by handle ID. Share each embedded icon across views and rows.
static LOGO: LazyLock<image::Handle> = LazyLock::new(|| image::Handle::from_bytes(MARK));
static PACKAGE: LazyLock<image::Handle> = LazyLock::new(|| {
    image::Handle::from_bytes(include_bytes!(concat!(env!("OUT_DIR"), "/package.png")).as_slice())
});
static PAIRING: LazyLock<image::Handle> = LazyLock::new(|| {
    image::Handle::from_bytes(include_bytes!(concat!(env!("OUT_DIR"), "/pairing.png")).as_slice())
});
static SHIELD: LazyLock<image::Handle> = LazyLock::new(|| {
    image::Handle::from_bytes(include_bytes!(concat!(env!("OUT_DIR"), "/shield.png")).as_slice())
});
static PHONE: LazyLock<image::Handle> = LazyLock::new(|| {
    image::Handle::from_bytes(include_bytes!(concat!(env!("OUT_DIR"), "/phone.png")).as_slice())
});
static CONSOLE: LazyLock<image::Handle> = LazyLock::new(|| {
    image::Handle::from_bytes(include_bytes!(concat!(env!("OUT_DIR"), "/console.png")).as_slice())
});
static MIRROR: LazyLock<image::Handle> = LazyLock::new(|| {
    image::Handle::from_bytes(include_bytes!(concat!(env!("OUT_DIR"), "/mirror.png")).as_slice())
});
static FOLDER: LazyLock<image::Handle> = LazyLock::new(|| {
    image::Handle::from_bytes(include_bytes!(concat!(env!("OUT_DIR"), "/folder.png")).as_slice())
});
static FILE: LazyLock<image::Handle> = LazyLock::new(|| {
    image::Handle::from_bytes(include_bytes!(concat!(env!("OUT_DIR"), "/file.png")).as_slice())
});
impl App {
    pub fn theme() -> Theme {
        Theme::custom(
            "Graphite",
            iced::theme::Palette {
                background: BG,
                text: INK,
                primary: CYAN,
                success: GREEN,
                warning: WARN,
                danger: RED,
            },
        )
    }
    pub fn view(&self, id: iced::window::Id) -> El<'_> {
        if let Some(console) = self.consoles.get(&id) {
            return iced::widget::responsive(move |size| console_view(id, console, size.height))
                .into();
        }
        if self.primary != Some(id) {
            return space::horizontal().into();
        }

        if let Some(dialog) = &self.sdk_dialog
            && !dialog.checking
        {
            return self.sdk_popup(dialog);
        }
        self.primary_view()
    }

    fn header(&self, labels: bool) -> El<'_> {
        let leading: El = match &self.page {
            Page::Explorer(b) => row![
                back_arrow(!b.copying),
                heading(tr!("File iPhone")),
                tag(b.phone.to_string())
            ]
            .align_y(Center)
            .spacing(12)
            .into(),
            Page::Monitor(panel) => back_arrow(panel.idle()),
            Page::Certificates(..) => {
                row![back_arrow(true), heading(tr!("Certificati di sviluppo"))]
                    .align_y(Center)
                    .spacing(12)
                    .into()
            }
            Page::Settings => row![back_arrow(true), heading(tr!("Impostazioni"))]
                .align_y(Center)
                .spacing(12)
                .into(),
            Page::Personal(..) => row![back_arrow(true), heading("Personal Team")]
                .align_y(Center)
                .spacing(12)
                .into(),
            _ => row![
                image(&*LOGO).width(36),
                text("XAppStudio").font(bold()).size(22)
            ]
            .align_y(Center)
            .spacing(10)
            .into(),
        };
        let home = matches!(self.page, Page::Home | Page::Signing(_));
        let enabled = !self.wifi && !self.scanning && self.selected.is_some();
        let usb_tool =
            |icon: &'static image::Handle, name: &'static str, detail: &'static str, msg: Msg| {
                let content = row![
                    image(icon)
                        .width(20)
                        .opacity(if enabled { 1. } else { 0.6_f32 }),
                    labels.then(|| text(name).font(bold()).size(14))
                ]
                .align_y(Center)
                .spacing(7);
                tooltip(
                    button(content)
                        .padding([9, 10])
                        .on_press_maybe(enabled.then_some(msg))
                        .style(quiet_action),
                    column![
                        text(detail).size(14),
                        (!enabled).then(|| hint(if self.scanning {
                            tr!("Ricerca dispositivi in corso…")
                        } else {
                            tr!("Seleziona un dispositivo USB")
                        }))
                    ]
                    .spacing(3),
                    tooltip::Position::Bottom,
                )
                .style(panel)
                .gap(6)
            };
        row![
            leading,
            space::horizontal(),
            (home || matches!(self.page, Page::Monitor(_))).then(|| {
                usb_tool(
                    &CONSOLE,
                    tr!("Diagnostica"),
                    tr!("Debug app, syslog e diagnostica iOS"),
                    Msg::Diagnostics,
                )
            }),
            home.then(|| {
                usb_tool(
                    &PAIRING,
                    tr!("Pairing"),
                    tr!("Pairing USB e immagine di sviluppo"),
                    Msg::Pairing,
                )
            }),
            home.then(|| {
                usb_tool(
                    &MIRROR,
                    tr!("Schermo"),
                    tr!("Mirroring iPhone"),
                    Msg::Mirror,
                )
            }),
            home.then(|| {
                usb_tool(
                    &FOLDER,
                    tr!("File"),
                    tr!("Esplora file iPhone"),
                    Msg::Explore,
                )
            }),
            home.then(|| tooltip(
                button(text(symbol("\u{e713}", "⚙")).font(ICON_FONT).size(20))
                    .padding([9, 10])
                    .on_press(Msg::Settings)
                    .style(quiet_action),
                text(tr!("Impostazioni")).size(14),
                tooltip::Position::Bottom,
            )
            .style(panel)
            .gap(6)),
            (!home).then(|| self.usb_status())
        ]
        .align_y(Center)
        .spacing(4)
        .into()
    }

    fn usb_status(&self) -> iced::widget::Text<'static> {
        if self.wifi {
            let label = if self.scanning {
                "Wi-Fi …".to_owned()
            } else {
                format!("Wi-Fi · {}", self.phones.len())
            };
            return text(label)
                .size(14)
                .font(bold())
                .color(if self.selected.is_some() { GREEN } else { DIM });
        }
        let (label, color) = match self.phones.len() {
            _ if self.scanning => (tr!("Ricerca USB in corso…").into(), DIM),
            _ if self.usb_error.is_some() => (tr!("Errore USB").into(), WARN),
            0 => (tr!("USB in attesa").into(), DIM),
            1 => (tr!("USB connesso").into(), GREEN),
            n => (tr!("{n} dispositivi USB",), GREEN),
        };
        text(format!("●  {label}"))
            .size(14)
            .font(bold())
            .color(color)
    }

    fn error_notice(&self) -> Option<El<'_>> {
        self.error.as_ref().map(|e| {
            tile(
                row![
                    text(e)
                        .size(14)
                        .width(Fill)
                        .color(RED)
                        .wrapping(text::Wrapping::WordOrGlyph),
                    action(tr!("Chiudi"), Some(Msg::Dismiss), false)
                ]
                .align_y(Center)
                .spacing(12),
            )
        })
    }

    fn primary_view(&self) -> El<'_> {
        if let Page::Monitor(panel) = &self.page
            && panel.tool == Tool::Mirror
            && panel.modern()
        {
            return container(self.screen_view(panel))
                .padding(if panel.fullscreen { 8 } else { NAV_PADDING })
                .height(Fill)
                .width(Fill)
                .into();
        }
        let body = || column![self.header(false), self.error_notice()].spacing(14);
        let page: El = match &self.page {
            Page::Settings => self.settings_view(),
            Page::Personal(inventory, paths) => self.personal(inventory.as_ref(), paths),
            Page::Certificates(data, pending) => self.certificates_view(data, pending),
            Page::RemoveProfile(_, phone, profile) => tile(column![
                heading(tr!("Eliminare il profilo dall’iPhone?")),
                text(phone.to_string()),
                text(&profile.app).font(bold()),
                text(format!("UUID   {}", profile.uuid)),
                text(tr!("Scadenza   {}", profile.expiry)),
                text(tr!("Se il profilo è in uso, l’app potrebbe non avviarsi più. L’app e i file locali restano sul dispositivo e sul PC.")).color(WARN),
                row![
                    action(tr!("Annulla"), Some(Msg::Cancel), false),
                    action(tr!("Conferma eliminazione"), Some(Msg::ConfirmRemoval), true).style(destructive)
                ].spacing(10)
            ].spacing(12)).into(),
            Page::Home | Page::Signing(_) => return self.home_view(),
            Page::Monitor(panel) => Self::device_tools(panel),
            Page::Explorer(browser) => {
                return container(body().push(explorer(browser)).height(Fill))
                    .padding(NAV_PADDING)
                    .into();
            }
            Page::Advanced(draft) => self.options(draft),
            Page::Building => tile(
                column![
                    heading(tr!("Compilazione locale in corso…")),
                    text(self.project.project.to_string_lossy()).wrapping(text::Wrapping::WordOrGlyph)
                ]
                .spacing(12),
            ),
            Page::Project => self.project_view(),
            Page::Login { remote_mac } => self.login_view(*remote_mac),
            Page::Challenge(req, _) => self.challenge_view(req),
            Page::Team(names, _) => self.team_view(names),
            Page::Confirm(out) => self.confirmation(out),
            Page::Cancelling => tile(heading(tr!("Annullamento…"))),
            Page::Busy(label) => {
                let stage = match self.phase {
                    None => label,
                    Some(Phase::Reading) => tr!("Controllo del pacchetto"),
                    Some(Phase::Account) => tr!("Verifica della sessione Apple"),
                    Some(Phase::Certificate) => tr!("Preparazione del certificato"),
                    Some(Phase::Profiles) => tr!("Registrazione e download dei profili"),
                    Some(Phase::Signing) => tr!("Firma degli eseguibili"),
                    Some(Phase::Checking) => tr!("Controllo della firma"),
                    Some(Phase::Installing(_)) if self.wifi => "Wi-Fi",
                    Some(Phase::Installing(_)) => tr!("Installazione USB"),
                    Some(Phase::Saving) => tr!("Salvataggio dell’IPA"),
                };
                let mut form = column![tag(tr!("IN CORSO")).color(CYAN), heading(stage)].spacing(16);
                if let Some(progress) = &self.installation {
                    let pulse = progress.pulse;
                    let track = iced::gradient::Linear::new(iced::Degrees(90.))
                        .add_stop(pulse - 0.17, EDGE)
                        .add_stop(pulse, color!(0x37678a))
                        .add_stop(pulse + 0.17, EDGE);
                    let label = if progress.value < 1. {
                        tr!("Trasferimento e preparazione sull’iPhone…").to_owned()
                    } else {
                        format!("{}%", progress.value.floor() as u32)
                    };
                    form = form
                        .push(progress_bar(0.0..=100.0, progress.value).girth(12).style(move |_| progress_bar::Style {
                            background: iced::Gradient::Linear(track).into(),
                            bar: CYAN.into(),
                            border: Border::default().rounded(6),
                        }))
                        .push(text(label));
                }
                tile(form)
            }
            Page::Complete(s) => tile(
                column![
                    tag(tr!("OPERAZIONE COMPLETATA")).color(GREEN),
                    text(s),
                    action(tr!("Fine"), Some(Msg::Cancel), true)
                ]
                .spacing(16),
            ),
        };
        let centered = |content| {
            scrollable(
                container(container(content).padding([16, 22]).max_width(880)).center_x(Fill),
            )
        };
        if matches!(
            self.page,
            Page::Monitor(_) | Page::Personal(..) | Page::Certificates(..) | Page::Settings
        ) {
            let header =
                container(self.header(false)).padding(iced::Padding::from(NAV_PADDING).bottom(0));
            let content = column![self.error_notice(), page].spacing(20);
            return column![header, centered(content).height(Fill)]
                .height(Fill)
                .into();
        }
        centered(body().push(page)).into()
    }
}
#[cfg(test)]
fn view_labels(mut view: El<'_>) -> Vec<String> {
    use iced::{
        Rectangle, Size,
        advanced::{
            Layout,
            layout::Limits,
            widget::{Id, Operation, Tree},
        },
    };

    #[derive(Default)]
    struct Labels(Vec<String>);
    impl Operation for Labels {
        fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
            visit(self);
        }
        fn text(&mut self, _: Option<&Id>, _: Rectangle, text: &str) {
            self.0.push(text.to_owned());
        }
    }

    let renderer = iced::Renderer::new(UI_FONT, iced::Pixels(16.));
    let mut tree = Tree::new(view.as_widget());
    let limits = Limits::new(Size::ZERO, Size::new(530., 430.));
    let layout = view.as_widget_mut().layout(&mut tree, &renderer, &limits);
    let mut labels = Labels::default();
    view.as_widget_mut()
        .operate(&mut tree, Layout::new(&layout), &renderer, &mut labels);
    labels.0
}

#[test]
fn back_button_returns_home_from_the_same_corner_unless_busy() {
    use iced::{
        Event, Point, Rectangle, Size,
        advanced::{Layout, Shell, clipboard, layout::Limits, widget::Tree},
        mouse::{Button, Cursor, Event as Mouse},
    };
    let renderer = iced::Renderer::new(UI_FONT, iced::Pixels(16.));
    for size in [Size::new(530., 430.), Size::new(1920., 1080.)] {
        let phone = super::Phone("usb".into());
        let mut copying = super::explorer::Browser::new(phone.clone());
        copying.copying = true;
        let mut mirror = Monitor::new(Tool::Mirror, phone.clone(), None);
        mirror.version = Some("27".into());
        let mut busy = Monitor::new(Tool::Pairing, phone.clone(), None);
        busy.pending = Some(Action::CheckConnection);
        for (page, enabled) in [
            (
                Page::Explorer(Box::new(super::explorer::Browser::new(phone.clone()))),
                true,
            ),
            (Page::Explorer(Box::new(copying)), false),
            (Page::Settings, true),
            (Page::Personal(None, vec![]), true),
            (
                Page::Monitor(Box::new(Monitor::new(Tool::Pairing, phone, None))),
                true,
            ),
            (Page::Monitor(Box::new(busy)), false),
            (Page::Monitor(Box::new(mirror)), true),
        ] {
            let mut app = App {
                page,
                ..App::default()
            };
            let mut view = app.primary_view();
            let mut tree = Tree::new(view.as_widget());
            let layout =
                view.as_widget_mut()
                    .layout(&mut tree, &renderer, &Limits::new(Size::ZERO, size));
            let mut messages = Vec::new();
            for event in [
                Mouse::ButtonPressed(Button::Left),
                Mouse::ButtonReleased(Button::Left),
            ] {
                view.as_widget_mut().update(
                    &mut tree,
                    &Event::Mouse(event),
                    Layout::new(&layout),
                    Cursor::Available(Point::new(31., 31.)),
                    &renderer,
                    &mut clipboard::Null,
                    &mut Shell::new(&mut messages),
                    &Rectangle::with_size(size),
                );
            }
            drop(view);
            if !enabled {
                assert!(messages.is_empty());
            } else {
                assert!(matches!(messages.as_slice(), [Msg::Cancel]));
                let _ = app.update(messages.pop().unwrap());
                assert!(matches!(app.page, Page::Home));
            }
        }
    }
}

#[test]
fn explorer_toolbar_keeps_long_paths_and_controls_on_one_line() {
    use iced::{
        Size,
        advanced::{layout::Limits, widget::Tree},
    };
    use xapp_signer::commands::device::debug::files::Access;

    let mut browser = super::explorer::Browser::new(super::Phone("usb".into()));
    browser.access = Some(Access::Media);
    browser.path = "/DCIM/100APPLE".repeat(12);
    let renderer = iced::Renderer::new(UI_FONT, iced::Pixels(16.));
    for width in [530., 768., 1920.] {
        let mut view = explorer(&browser);
        let mut tree = Tree::new(view.as_widget());
        let limits = Limits::new(Size::ZERO, Size::new(width - 28., 400.));
        let layout = view.as_widget_mut().layout(&mut tree, &renderer, &limits);
        let toolbar = &layout.children()[0];
        assert_eq!(toolbar.children().len(), 6);
        assert!(toolbar.bounds().height <= 40.);
        for control in toolbar.children() {
            let bounds = control.bounds();
            assert!(
                bounds.width >= 32. && bounds.x + bounds.width <= width - 28.,
                "{bounds:?}"
            );
        }
    }
}

#[test]
fn explorer_shows_all_visible_entries_in_list_and_preview() {
    use super::explorer::Event;
    use xapp_signer::commands::device::debug::files::Access;
    use xapp_signer::commands::device::debug::files::Entry;
    let mut browser = super::explorer::Browser::new(super::Phone("usb".into()));
    let _ = browser.load("/DCIM".into());
    let visible: Vec<_> = (0..100)
        .map(|i| format!("file-{i}"))
        .chain(["file.HEIC".into(), "file.aae.jpg".into()])
        .collect();
    let entries = visible
        .iter()
        .cloned()
        .chain(["file.AAE".into(), "file.aae".into(), "file.AaE".into()])
        .map(|name| Entry {
            name,
            info: Err("USB".into()),
        })
        .collect();
    let _ = browser.update(Event::Loaded(
        browser.pending.unwrap(),
        "/DCIM".into(),
        Ok((Access::Media, entries)),
    ));
    for preview in [false, true] {
        browser.preview = preview;
        let labels = view_labels(explorer(&browser));
        let names = labels.iter().filter(|s| s.starts_with("file"));
        assert!(names.eq(visible.iter()));
    }
}

#[test]
fn dotnet_ipa_shows_sdk_selection_only_for_the_local_package() {
    let id = iced::window::Id::unique();
    let mut app = App {
        primary: Some(id),
        sdk_choice: Some("iPhoneOS27.3.sdk".into()),
        ..App::default()
    };
    let labels = |app: &App| view_labels(app.view(id));
    let _ = app.update(Msg::Project("App.csproj".into()));
    let _ = app.update(Msg::IosPackage(true));
    let build = labels(&app);
    assert!(build.iter().any(|label| label == "Scegli SDK"));
    assert!(build.iter().any(|label| label == "iPhoneOS27.3.sdk"));
    let _ = app.update(Msg::PickSdk);
    let setup = labels(&app);
    assert!(setup.iter().any(|label| label == "Scegli cartella"));
    assert!(!setup.iter().any(|label| label == "Continua senza SDK"));
    let _ = app.update(Msg::Cancel);
    let _ = app.update(Msg::IosPackage(false));
    assert!(!labels(&app).iter().any(|label| label == "Scegli SDK"));
}

#[test]
fn usb_logs_fill_available_space_with_or_without_messages() {
    let mut panel = Monitor::new(Tool::Debug, super::Phone("usb".into()), None);
    for line in [None, Some("Demo[1] <Info>: ready")] {
        panel.lines.extend(line.map(String::from));
        let size = devices::usb_logs(&panel, true).as_widget().size();
        assert_eq!(size.width, Fill);
        assert_eq!(size.height, Fill);
        assert_eq!(
            devices::usb_logs(&panel, false).as_widget().size().height,
            iced::Length::Shrink
        );
    }
}
