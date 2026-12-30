//! Consume bounded Rust channels and rotate RGBA frames for Iced.
use super::{Event, Frame, Status};
use anyhow::{Context, Result, ensure};
use futures::{SinkExt, channel::mpsc::Sender};
use iced::widget::image::Handle;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    sync::{Notify, mpsc},
    time::timeout,
};
use xdevice::mirror::{self, Command, Event as Message, Input, Layout};

#[derive(Clone)]
pub struct Display {
    pub started: Instant,
    pub hid: bool,
    pub indigo: bool,
    pub id: Arc<()>,
    pub sender: mpsc::Sender<Input>,
}

fn size(layout: &Layout) -> Result<usize> {
    ensure!(
        (1..=8192).contains(&layout.stride)
            && (1..=8192).contains(&layout.rows)
            && (1..=layout.stride).contains(&layout.width)
            && (1..=layout.rows).contains(&layout.height)
            && layout.stride * layout.rows <= 24 * 1024 * 1024
            && matches!(layout.panel.rotation, 0 | 90 | -90 | 180),
        xapp_signer::tr!("Formato video CoreDevice non valido")
    );
    Ok((layout.stride * layout.rows * 4) as usize)
}

fn render(layout: &Layout, mut pixels: Vec<u8>) -> Result<(Handle, u32, u32)> {
    ensure!(
        pixels.len() == size(layout)?,
        xapp_signer::tr!("Fotogramma incompleto")
    );
    let row = layout.width as usize * 4;
    let stride = layout.stride as usize * 4;
    if row != stride {
        for y in 1..layout.height as usize {
            pixels.copy_within(y * stride..y * stride + row, y * row);
        }
    }
    pixels.truncate(row * layout.height as usize);

    let raw = image::RgbaImage::from_raw(layout.width, layout.height, pixels)
        .context(xapp_signer::tr!("Buffer video non valido"))?;
    let image = match layout.panel.rotation {
        90 => image::imageops::rotate90(&raw),
        -90 => image::imageops::rotate270(&raw),
        180 => image::imageops::rotate180(&raw),
        _ => raw,
    };
    let (w, h) = image.dimensions();
    Ok((Handle::from_rgba(w, h, image.into_raw()), w, h))
}

pub async fn stream(
    udid: &str,
    id: &Arc<()>,
    ready: &Notify,
    tx: &mut Sender<Event>,
) -> Result<()> {
    let (input, commands) = mpsc::channel(1);
    let (events, mut reader) = mpsc::channel(2);
    let serial = udid.to_owned();
    let mut task = tokio::spawn(async move { mirror::stream(&serial, commands, events).await });
    tokio::select! {
        result = &mut task => result?,
        result = receive(&mut reader, &input, id, ready, tx) => result,
    }
}

async fn receive(
    reader: &mut mpsc::Receiver<Message>,
    input: &mpsc::Sender<Command>,
    id: &Arc<()>,
    ready: &Notify,
    tx: &mut Sender<Event>,
) -> Result<()> {
    let (mut sender, mut commands) = mpsc::channel::<Input>(32);
    let mut key = Arc::new(());
    let mut current: Option<Layout> = None;
    let mut pending = None;
    let mut deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let message = tokio::select! {
            result = tokio::time::timeout_at(deadline, reader.recv()) => result
                .context(xapp_signer::tr!("Nessuna immagine. Verifica la DDI e chiudi le app che usano la fotocamera."))?
                .context(xapp_signer::tr!("Canale USB chiuso"))?,
            Some(command) = commands.recv(), if pending.is_none() && current.is_some() => {
                let panel = current.as_ref().unwrap().panel.clone();
                timeout(Duration::from_secs(2), input.send(Command { panel, input: command })).await??;
                pending = Some(key.clone());
                continue;
            }
        };
        match message {
            Message::Notice(reason) => tx.send(Event::Notice(id.clone(), reason)).await?,
            Message::Sent | Message::Refused(_) | Message::Failed(_) => {
                let sent = pending
                    .take()
                    .context(xapp_signer::tr!("Conferma HID inattesa"))?;
                if !Arc::ptr_eq(&sent, &key) {
                    continue;
                }
                if !matches!(message, Message::Sent) {
                    while commands.try_recv().is_ok() {}
                }
                match message {
                    Message::Failed(reason) => {
                        tx.send(Event::Notice(id.clone(), reason)).await?;
                    }
                    Message::Refused(reason) => {
                        tx.send(Event::Mouse(key.clone(), Status::Refused(reason)))
                            .await?
                    }
                    _ => tx.send(Event::Mouse(key.clone(), Status::Hid)).await?,
                }
            }
            Message::Frame(layout, pixels) => {
                let started = Instant::now();
                let (layout, (image, width, height)) = tokio::task::spawn_blocking(move || {
                    render(&layout, pixels).map(|rendered| (layout, rendered))
                })
                .await??;
                if current.as_ref() != Some(&layout) {
                    (sender, commands) = mpsc::channel(32);
                    key = Arc::new(());
                }
                let source = Display {
                    started,
                    hid: layout.hid,
                    indigo: layout.indigo,
                    id: key.clone(),
                    sender: sender.clone(),
                };
                current = Some(layout);
                tx.send(Event::Frame(
                    id.clone(),
                    Frame {
                        image,
                        width,
                        height,
                        source,
                    },
                ))
                .await?;
                ready.notified().await;
                deadline = tokio::time::Instant::now() + Duration::from_secs(16);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt;
    fn sample() -> Layout {
        Layout {
            panel: mirror::Panel {
                rotation: 90,
                ..Default::default()
            },
            width: 2,
            height: 1,
            stride: 3,
            rows: 1,
            hid: true,
            indigo: false,
        }
    }

    #[tokio::test]
    async fn stream_rotates_crops_saves_and_exchanges_hid_on_the_same_session() {
        let (helper, mut reader) = mpsc::channel(2);
        let (writer, mut commands) = mpsc::channel(1);
        let id = Arc::new(());
        let ready = Notify::new();
        let (mut tx, mut rx) = futures::channel::mpsc::channel(1);
        let client = receive(&mut reader, &writer, &id, &ready, &mut tx);
        let driver = async {
            helper
                .send(Message::Frame(
                    sample(),
                    vec![3, 2, 1, 255, 6, 5, 4, 255, 0, 0, 0, 0],
                ))
                .await
                .unwrap();
            let Some(Event::Frame(session, frame)) = rx.next().await else {
                panic!()
            };
            assert!(Arc::ptr_eq(&session, &id));
            let d = &frame.source;
            assert_eq!((frame.width, frame.height), (1, 2));
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("frame.png");
            frame.save(&path).unwrap();
            assert_eq!(
                image::open(path).unwrap().to_rgba8().into_raw(),
                [3, 2, 1, 255, 6, 5, 4, 255]
            );
            d.sender
                .try_send(Input::Gesture {
                    start: [0., 0.],
                    end: [0., 0.5],
                    ms: 200,
                })
                .unwrap();
            ready.notify_one();
            let cmd = commands.recv().await.unwrap();
            assert_eq!(cmd.panel.rotation, 90);
            assert!(matches!(cmd.input, Input::Gesture { ms: 200, .. }));
            helper.send(Message::Sent).await.unwrap();
            drop(helper);
            assert!(
                matches!(rx.next().await,Some(Event::Mouse(key,Status::Hid)) if Arc::ptr_eq(&key,&d.id))
            );
        };
        let (result, ()) = timeout(Duration::from_secs(5), async {
            tokio::join!(client, driver)
        })
        .await
        .unwrap();
        assert_eq!(result.unwrap_err().to_string(), "Canale USB chiuso");
    }

    #[tokio::test]
    async fn reject_truncated_frames_and_oversized_or_invalid_layouts() {
        let mut layout = sample();
        assert!(render(&layout, vec![0; 11]).is_err());
        layout.width = 4;
        assert!(size(&layout).is_err());
        layout.width = 2;
        layout.panel.rotation = 45;
        assert!(size(&layout).is_err());
        layout.panel.rotation = 0;
        layout.stride = 8192;
        layout.rows = 8192;
        assert!(size(&layout).is_err());
    }
}
