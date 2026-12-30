mod core;
mod movie;
use super::{DebugEvent, Msg, input};
use futures::SinkExt;
use iced::{Task, mouse::ScrollDelta, widget::image::Handle};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Notify;
use xapp_signer::tr;
use xdevice::mirror::Input;

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Hid,
    Busy,
    Refused(String),
}
impl Status {
    fn ready(&self) -> bool {
        matches!(self, Self::Hid | Self::Refused(_))
    }
    pub fn label(&self) -> (&str, &str) {
        match self {
            Self::Hid => (
                xapp_signer::tr!("Touch HID"),
                xapp_signer::tr!(
                    "Clic, pressione prolungata o trascinamento. Usa la rotellina per scorrere. Tastiera HID USA."
                ),
            ),
            Self::Busy => (
                xapp_signer::tr!("Comando in corso…"),
                xapp_signer::tr!("Attendi la risposta dell’iPhone."),
            ),
            Self::Refused(reason) => (xapp_signer::tr!("Comando non eseguito"), reason),
        }
    }
}

#[derive(Clone)]
pub struct Frame {
    pub image: Handle,
    pub width: u32,
    pub height: u32,
    pub source: core::Display,
}
impl Frame {
    fn save(&self, path: &Path) -> anyhow::Result<()> {
        use image::ImageEncoder;
        let Handle::Rgba { pixels, .. } = &self.image else {
            anyhow::bail!(xapp_signer::tr!("Immagine non decodificata"))
        };
        let mut file = output_file(path)?;
        image::codecs::png::PngEncoder::new(file.as_file_mut()).write_image(
            pixels,
            self.width,
            self.height,
            image::ExtendedColorType::Rgba8,
        )?;
        file.persist_noclobber(path)?;
        Ok(())
    }
}

fn output_file(path: &Path) -> anyhow::Result<tempfile::NamedTempFile> {
    anyhow::ensure!(!path.try_exists()?, tr!("Scegli un nome file nuovo."));
    let dir = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!(tr!("Percorso non valido")))?;
    Ok(tempfile::NamedTempFile::new_in(dir)?)
}

async fn destination(extension: &'static str) -> Option<PathBuf> {
    let file = rfd::AsyncFileDialog::new()
        .set_file_name(format!("iPhone.{extension}"))
        .add_filter(extension.to_ascii_uppercase(), &[extension])
        .save_file()
        .await?;
    let mut path = file.path().to_owned();
    if path.extension().is_none() {
        path.set_extension(extension);
    }
    Some(path)
}

#[derive(Clone)]
pub enum Event {
    Start,
    Button(&'static str),
    Notice(Arc<()>, String),
    Stop,
    Key(String),
    Move(Option<input::Pointer>),
    Scroll(ScrollDelta),
    Down,
    Up,
    Mouse(Arc<()>, Status),
    Save,
    Saved(Arc<()>, Result<Option<PathBuf>, String>),
    Record,
    Destination(Arc<()>, Option<PathBuf>),
    Finish,
    Recorded(Result<PathBuf, String>),
    Frame(Arc<()>, Frame),
    Disconnected(Arc<()>, String),
}
pub fn message(e: Event) -> Msg {
    Msg::Debug(DebugEvent::Screen(e))
}
struct Session {
    id: Arc<()>,
    _handle: iced::task::Handle,
    ready: Arc<Notify>,
}

#[derive(Default)]
enum Video {
    #[default]
    Idle,
    Choosing(Arc<()>),
    Active(movie::Recording),
    Saving,
}

pub enum Leave {
    Home,
    Close(iced::window::Id),
}

#[derive(Default)]
pub struct Screen {
    video: Video,
    leave: Option<Leave>,
    screenshot: Option<Arc<()>>,
    pub saved: Option<String>,
    pub mouse_status: Option<Status>,
    session: Option<Session>,
    pub frame: Option<Frame>,
    pub connection: String,
    pub notice: String,
    pub fps: Option<f64>,
    pub latency: u128,
    sample: Option<(Instant, u32)>,
    pub cursor: Option<input::Pointer>,
    down: Option<([f64; 2], Instant)>,
    scroll: f64,
}

fn capture_stream(
    id: Arc<()>,
    udid: String,
    ready: Arc<Notify>,
) -> impl futures::Stream<Item = Event> + Send {
    iced::stream::channel(1, async move |mut tx| {
        loop {
            let result = core::stream(&udid, &id, &ready, &mut tx).await;
            let reason = match result {
                Err(e) => format!("USB · {e:#}"),
                Ok(()) => xapp_signer::tr!("Connessione USB chiusa").into(),
            };
            if tx
                .send(Event::Disconnected(id.clone(), reason))
                .await
                .is_err()
            {
                break;
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    })
}

impl Screen {
    pub fn active(&self) -> bool {
        self.session.is_some()
    }
    pub fn stop(&mut self) {
        self.finish();
        self.session = None;
        self.notice.clear();
        self.lost(String::new());
    }
    pub fn can_record(&self) -> bool {
        self.frame.is_some() && matches!(self.video, Video::Idle)
    }
    pub fn can_save(&self) -> bool {
        self.frame.is_some() && self.screenshot.is_none()
    }
    pub fn recording(&self) -> Option<Duration> {
        match &self.video {
            Video::Active(rec) => Some(rec.started.elapsed()),
            _ => None,
        }
    }
    pub fn saving(&self) -> bool {
        matches!(self.video, Video::Saving)
    }
    pub fn pending_video(&self) -> bool {
        matches!(self.video, Video::Active(_) | Video::Saving)
    }
    pub fn leave_after_save(&mut self, leave: Leave) {
        self.finish();
        if !matches!(self.leave, Some(Leave::Close(_))) {
            self.leave = Some(leave);
        }
    }
    fn finish(&mut self) {
        match std::mem::take(&mut self.video) {
            Video::Active(rec) => {
                rec.finish(Instant::now());
                self.video = Video::Saving;
            }
            Video::Saving => self.video = Video::Saving,
            _ => {}
        }
    }
    pub fn activation_point(&self) -> Option<[f64; 2]> {
        let point = self.cursor?.pixel;
        self.mouse_status
            .as_ref()
            .is_some_and(Status::ready)
            .then_some(point)
    }
    fn lost(&mut self, reason: String) {
        self.scroll = 0.;
        self.mouse_status = None;
        self.down = None;
        self.cursor = None;
        self.frame = None;
        self.connection = reason;
        self.sample = None;
        self.fps = None;
        self.latency = 0;
    }
    fn send_gesture(&mut self, command: Input, error: &mut Option<String>) {
        let Some(frame) = &self.frame else { return };
        match frame.source.sender.try_send(command) {
            Ok(()) => {
                self.mouse_status = Some(Status::Busy);
                *error = None;
            }
            Err(_) => {
                *error = Some(
                    xapp_signer::tr!("Mouse USB non disponibile. Riapri Mirroring iPhone.").into(),
                )
            }
        }
    }

    fn flush_scroll(&mut self, error: &mut Option<String>) {
        // Accumulate fine wheel deltas so they cannot become taps.
        if self.scroll.abs() < 0.04 {
            return;
        }
        let (Some([x, y]), Some(frame)) = (self.activation_point(), &self.frame) else {
            return;
        };
        let x = x / f64::from(frame.width);
        let y = y / f64::from(frame.height);
        // Keep both ends inside the display, away from system edge gestures.
        let distance = std::mem::take(&mut self.scroll);
        let start = y.clamp(0.06 - distance.min(0.), 0.94 - distance.max(0.));
        self.send_gesture(
            Input::Gesture {
                start: [x, start],
                end: [x, start + distance],
                ms: 160,
            },
            error,
        );
    }

    pub fn update(&mut self, event: Event, udid: &str, error: &mut Option<String>) -> Task<Msg> {
        match event {
            Event::Start if !self.active() => {
                let id = Arc::new(());
                let ready = Arc::new(Notify::new());
                let stream = capture_stream(id.clone(), udid.to_owned(), ready.clone());
                let (task, handle) = Task::run(stream, message).abortable();
                self.session = Some(Session {
                    id,
                    _handle: handle.abort_on_drop(),
                    ready,
                });
                return task;
            }
            Event::Stop => self.stop(),
            Event::Key(key) => {
                if let Some(frame) = &self.frame
                    && frame.source.hid
                    && frame.source.sender.try_send(Input::Key { key }).is_err()
                {
                    *error = Some(
                        xapp_signer::tr!("Tastiera occupata. Attendi prima di continuare.").into(),
                    );
                }
            }
            Event::Move(p) => {
                self.cursor = p;
                if p.is_none() {
                    self.scroll = 0.;
                }
                if self.activation_point().is_none() {
                    self.down = None;
                }
            }
            Event::Scroll(delta)
                if self.down.is_none()
                    && self.cursor.is_some()
                    && self.frame.as_ref().is_some_and(|f| f.source.hid) =>
            {
                let lines = match delta {
                    ScrollDelta::Lines { y, .. } => y,
                    ScrollDelta::Pixels { y, .. } => y / 40.,
                };
                if lines.is_finite() && lines != 0. {
                    // Coalesce wheel events while the phone processes the previous gesture.
                    let distance = f64::from(lines) * 0.14;
                    self.scroll = (self.scroll + distance).clamp(-0.55, 0.55);
                    self.flush_scroll(error);
                }
            }
            Event::Down => {
                self.scroll = 0.;
                self.down = self.activation_point().map(|p| (p, Instant::now()));
            }
            Event::Up => {
                if let Some(((start, at), end)) = self.down.take().zip(self.activation_point())
                    && let Some(frame) = &self.frame
                    && frame.source.hid
                {
                    let elapsed = at.elapsed();
                    let moved = (start[0] - end[0]).hypot(start[1] - end[1]) >= 5.;
                    let command = {
                        if elapsed > Duration::from_secs(5) {
                            *error = Some(
                                xapp_signer::tr!(
                                    "Gesto troppo lungo. Rilascia entro cinque secondi."
                                )
                                .into(),
                            );
                            return Task::none();
                        }
                        let relative = |p: [f64; 2]| {
                            [
                                p[0] / f64::from(frame.width),
                                p[1] / f64::from(frame.height),
                            ]
                        };
                        Input::Gesture {
                            start: relative(start),
                            end: relative(if moved { end } else { start }),
                            ms: elapsed.as_millis() as u64,
                        }
                    };
                    self.send_gesture(command, error);
                }
            }
            Event::Button(button) => {
                if let Some(d) = self.frame.as_ref().map(|f| &f.source)
                    && d.indigo
                    && d.sender.try_send(Input::Button { button }).is_err()
                {
                    *error = Some(xapp_signer::tr!("Canale dei pulsanti occupato.").into());
                }
            }
            Event::Notice(id, reason)
                if self
                    .session
                    .as_ref()
                    .is_some_and(|s| Arc::ptr_eq(&s.id, &id)) =>
            {
                self.notice = reason.clone();
                *error = Some(reason);
            }
            Event::Mouse(key, status)
                if self
                    .frame
                    .as_ref()
                    .is_some_and(|f| f.source.hid && Arc::ptr_eq(&f.source.id, &key)) =>
            {
                if let Status::Refused(reason) = &status {
                    self.scroll = 0.;
                    *error = Some(reason.clone())
                }
                self.mouse_status = Some(status);
                self.flush_scroll(error);
            }
            Event::Frame(id, frame)
                if self
                    .session
                    .as_ref()
                    .is_some_and(|s| Arc::ptr_eq(&s.id, &id)) =>
            {
                let now = Instant::now();
                if let Video::Active(rec) = &self.video {
                    rec.frame(now, &frame.image);
                }
                self.latency = now.duration_since(frame.source.started).as_millis();
                if let Some((start, count)) = &mut self.sample {
                    *count += 1;
                    let elapsed = now.duration_since(*start).as_secs_f64();
                    if elapsed >= 1. {
                        self.fps = Some(f64::from(*count) / elapsed);
                        self.sample = Some((now, 0));
                    }
                } else {
                    self.sample = Some((now, 0))
                }
                if self
                    .frame
                    .as_ref()
                    .is_some_and(|f| !Arc::ptr_eq(&f.source.id, &frame.source.id))
                {
                    self.down = None;
                    self.scroll = 0.;
                    self.cursor = None;
                    self.mouse_status = None;
                }
                if frame.source.hid {
                    self.mouse_status.get_or_insert(Status::Hid);
                }
                self.frame = Some(frame);
                self.connection.clear();
                self.session.as_ref().unwrap().ready.notify_one();
            }
            Event::Disconnected(id, reason)
                if self
                    .session
                    .as_ref()
                    .is_some_and(|s| Arc::ptr_eq(&s.id, &id)) =>
            {
                self.finish();
                self.notice.clear();
                self.lost(reason)
            }
            Event::Save if self.can_save() => {
                let frame = self.frame.as_ref().unwrap().clone();
                let id = Arc::new(());
                self.screenshot = Some(id.clone());
                self.saved = None;
                return Task::perform(
                    async move {
                        let Some(path) = destination("png").await else {
                            return Ok(None);
                        };
                        tokio::task::spawn_blocking(move || frame.save(&path).map(|_| Some(path)))
                            .await
                            .map_err(|e| e.to_string())?
                            .map_err(|e| tr!("Scegli un nuovo file PNG. {e}",))
                    },
                    move |r| message(Event::Saved(id.clone(), r)),
                );
            }
            Event::Saved(id, result)
                if self
                    .screenshot
                    .as_ref()
                    .is_some_and(|s| Arc::ptr_eq(s, &id)) =>
            {
                self.screenshot = None;
                match result {
                    Ok(Some(path)) => self.saved = Some(tr!("Salvato in {}", path.display())),
                    Ok(None) => {}
                    Err(e) => *error = Some(e),
                }
            }
            Event::Record if self.can_record() => {
                let id = Arc::new(());
                self.video = Video::Choosing(id.clone());
                self.saved = None;
                return Task::perform(destination("mov"), move |path| {
                    message(Event::Destination(id.clone(), path))
                });
            }
            Event::Destination(id, path) if matches!(&self.video, Video::Choosing(key) if Arc::ptr_eq(key, &id)) =>
            {
                self.video = Video::Idle;
                if let (Some(path), Some(frame)) = (path, &self.frame) {
                    let (rec, rx) = movie::Recording::new(Instant::now(), frame.image.clone());
                    self.video = Video::Active(rec);
                    return Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || movie::write(path, rx))
                                .await
                                .map_err(|e| e.to_string())?
                                .map_err(|e| tr!("Impossibile salvare il video. {e}",))
                        },
                        |result| message(Event::Recorded(result)),
                    );
                }
            }
            Event::Finish => self.finish(),
            Event::Recorded(result) if self.pending_video() => {
                self.video = Video::Idle;
                let leave = self.leave.take();
                match result {
                    Ok(path) => {
                        self.saved = Some(tr!("Salvato in {}", path.display()));
                        match leave {
                            Some(Leave::Home) => return Task::done(Msg::Cancel),
                            Some(Leave::Close(id)) => return Task::done(Msg::Close(id)),
                            None => {}
                        }
                    }
                    Err(e) => *error = Some(e),
                }
            }
            _ => {}
        }

        Task::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;
    fn frame(sender: mpsc::Sender<Input>) -> Frame {
        Frame {
            image: Handle::from_rgba(200, 100, vec![0u8; 80000]),
            width: 200,
            height: 100,
            source: core::Display {
                started: Instant::now(),
                hid: true,
                indigo: true,
                id: Arc::new(()),
                sender,
            },
        }
    }
    #[test]
    fn video_lifecycle_follows_the_mirror_session() {
        let mut s = Screen::default();
        let mut error = None;
        let _ = s.update(Event::Start, "usb", &mut error);
        let id = s.session.as_ref().unwrap().id.clone();
        let _ = s.update(
            Event::Frame(id.clone(), frame(mpsc::channel(1).0)),
            "usb",
            &mut error,
        );
        for cancel in [true, false] {
            assert!(s.can_record());
            let _ = s.update(Event::Record, "usb", &mut error);
            let Video::Choosing(key) = &s.video else {
                panic!()
            };
            let path = (!cancel).then(|| PathBuf::from("mirror.mov"));
            let _ = s.update(Event::Destination(key.clone(), path), "usb", &mut error);
            assert_eq!(s.recording().is_some(), !cancel);
        }
        assert!(s.can_save());
        let _ = s.update(Event::Finish, "usb", &mut error);
        assert!(s.active() && s.saving() && !s.can_record());
        let _ = s.update(Event::Recorded(Ok("mirror.mov".into())), "usb", &mut error);
        assert!(s.saved.as_ref().unwrap().contains("mirror.mov"));
        let (recording, mut rx) =
            movie::Recording::new(Instant::now(), s.frame.as_ref().unwrap().image.clone());
        s.video = Video::Active(recording);
        let _ = s.update(Event::Disconnected(id, "USB".into()), "usb", &mut error);
        assert!(s.saving() && !s.can_save());
        assert!(matches!(rx.try_recv(), Ok(movie::Packet::Image(..))));
        assert!(matches!(rx.try_recv(), Ok(movie::Packet::Finish(_))));
        s.leave_after_save(Leave::Home);
        let _ = s.update(Event::Recorded(Err("disk".into())), "usb", &mut error);
        assert_eq!(error.as_deref(), Some("disk"));
        assert!(!s.pending_video() && s.leave.is_none());
    }

    #[test]
    fn mirror_buttons_form_a_clickable_left_column() {
        use crate::{App, Monitor, Page, Phone, Tool, tests::click_view};
        let mut panel = Monitor::new(Tool::Mirror, Phone("usb".into()), None);
        panel.version = Some("27".into());
        panel.screen.frame = Some(frame(mpsc::channel(1).0));
        let app = App {
            primary: Some(iced::window::Id::unique()),
            page: Page::Monitor(Box::new(panel)),
            ..App::default()
        };
        for size in [iced::Size::new(530., 430.), iced::Size::new(768., 558.)] {
            let camera = if cfg!(windows) { "\u{E722}" } else { "PNG" };
            let capture = click_view(&app, size, |labels| [labels[camera], labels["REC"]]);
            assert!(matches!(
                capture.as_slice(),
                [
                    Msg::Debug(DebugEvent::Screen(Event::Save)),
                    Msg::Debug(DebugEvent::Screen(Event::Record))
                ]
            ));
            let messages = click_view(&app, size, |labels| {
                let points = if cfg!(windows) {
                    [
                        "\u{E80F}", "\u{E72E}", "\u{E993}", "\u{E995}", "\u{E74F}", "\u{E720}",
                    ]
                } else {
                    ["⌂", tr!("Lock"), "−", "+", tr!("Mute"), "Siri"]
                }
                .map(|glyph| labels[glyph]);
                assert!(points[0].x < size.width / 4.);
                assert!(
                    points
                        .windows(2)
                        .all(|p| p[0].x == p[1].x && p[0].y < p[1].y)
                );
                points
            });
            let buttons: Vec<_> = messages
                .into_iter()
                .filter_map(|msg| match msg {
                    Msg::Debug(DebugEvent::Screen(Event::Button(name))) => Some(name),
                    _ => None,
                })
                .collect();
            assert_eq!(
                buttons,
                ["home", "lock", "volume-down", "volume-up", "mute", "siri"]
            );
        }
    }

    #[test]
    fn wheel_scroll_tracks_cursor_coalesces_and_stays_inside_display() {
        let (sender, mut rx) = mpsc::channel(4);
        let f = frame(sender);
        let key = f.source.id.clone();
        let mut s = Screen {
            frame: Some(f),
            mouse_status: Some(Status::Hid),
            ..Default::default()
        };
        let mut error = None;
        let view = input::Viewport::fit(iced::Size::new(200., 200.), 200, 100);
        let point = |y| Event::Move(view.pointer(iced::Point::new(50., y)));
        let wheel = |y| Event::Scroll(ScrollDelta::Lines { x: 0., y });
        let ack = || Event::Mouse(key.clone(), Status::Hid);
        for event in [
            point(10.),
            wheel(1.),
            point(100.),
            Event::Down,
            wheel(-1.),
            point(10.),
            point(100.),
        ] {
            let _ = s.update(event, "usb", &mut error);
        }
        assert!(rx.try_recv().is_err());
        for event in [
            wheel(-1.),
            point(149.),
            Event::Scroll(ScrollDelta::Pixels { x: 0., y: 40. }),
            wheel(10.),
        ] {
            let _ = s.update(event, "usb", &mut error);
        }
        let Input::Gesture { start, end, .. } = rx.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(start, [0.25, 0.5]);
        assert!(end[0] == start[0] && end[1] < start[1]);
        assert!(rx.try_recv().is_err());
        let _ = s.update(ack(), "usb", &mut error);
        let Input::Gesture { start, end, .. } = rx.try_recv().unwrap() else {
            panic!()
        };
        assert!(start[1] > 0. && start[1] < end[1] && end[1] < 1.);
        for event in [
            wheel(-1.),
            point(10.),
            ack(),
            point(100.),
            Event::Scroll(ScrollDelta::Pixels { x: 0., y: 1. }),
        ] {
            let _ = s.update(event, "usb", &mut error);
        }
        assert!(rx.try_recv().is_err() && error.is_none());
    }

    #[test]
    fn png_export_preserves_existing_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("screen.png");
        let frame = frame(mpsc::channel(1).0);
        frame.save(&path).unwrap();
        assert_eq!(
            image::image_dimensions(&path).unwrap(),
            (frame.width, frame.height)
        );
        assert!(frame.save(&path).is_err());
    }
    #[test]
    fn hid_loss_keeps_video_and_discards_late_receipts() {
        let mut s = Screen::default();
        let mut error = None;
        let _ = s.update(Event::Start, "usb", &mut error);
        let id = s.session.as_ref().unwrap().id.clone();
        let (sender, mut rx) = mpsc::channel(4);
        let mut f = frame(sender);
        let key = f.source.id.clone();
        let _ = s.update(Event::Frame(id.clone(), f.clone()), "usb", &mut error);
        let view = input::Viewport::fit(iced::Size::new(200., 100.), 200, 100);
        let point = |x| Event::Move(view.pointer(iced::Point::new(x, 50.)));
        for e in [point(50.), Event::Down, point(150.), Event::Up] {
            let _ = s.update(e, "usb", &mut error);
        }
        assert!(matches!(
            rx.try_recv(),
            Ok(Input::Gesture {
                start: [0.25, 0.5],
                end: [0.75, 0.5],
                ..
            })
        ));
        let d = &mut f.source;
        d.hid = false;
        d.id = Arc::new(());
        let _ = s.update(Event::Frame(id.clone(), f), "usb", &mut error);
        let _ = s.update(Event::Mouse(key, Status::Hid), "usb", &mut error);
        assert_eq!(s.mouse_status, None);
        assert!(s.cursor.is_none() && s.frame.is_some());
        let _ = s.update(Event::Key("a".into()), "usb", &mut error);
        let _ = s.update(Event::Button("home"), "usb", &mut error);
        assert_eq!(rx.try_recv().unwrap(), Input::Button { button: "home" });
        assert!(rx.try_recv().is_err());
        let _ = s.update(Event::Disconnected(id, "HEVC".into()), "usb", &mut error);
        assert!(s.frame.is_none() && s.active());
        let _ = s.update(Event::Key("a".into()), "usb", &mut error);
        assert!(rx.try_recv().is_err());
        assert_eq!(s.connection, "HEVC");
    }

    #[test]
    fn typing_queues_keys_in_order_and_stops_with_capture() {
        let (sender, mut rx) = mpsc::channel(4);
        let f = frame(sender);
        let mut s = Screen {
            mouse_status: Some(Status::Hid),
            frame: Some(f),
            ..Default::default()
        };
        let mut error = None;
        for key in ["a", " ", "delete", "Return"] {
            let _ = s.update(Event::Key(key.into()), "usb", &mut error);
        }
        for key in ["a", " ", "delete", "Return"] {
            assert_eq!(rx.try_recv().unwrap(), Input::Key { key: key.into() });
        }
        s.stop();
        let _ = s.update(Event::Key("b".into()), "usb", &mut error);
        assert!(rx.try_recv().is_err() && rx.is_closed());
    }
}
