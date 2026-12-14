extern crate gpui_kit as gpui;
use anyhow::{Context as _, Result};
use daw_viewer_core::Timeline;
use gpui_kit::*;
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player};
use std::{fs::File, io::BufReader, path::PathBuf};

const COLORS: [u32; 6] = [0x70dfc0, 0xac9aff, 0xf2b67b, 0x69b6fa, 0xe98da6, 0xc3d77d];
const MUTED: u32 = 0x939daa;
const EDGE: u32 = 0x30353f;

struct Viewer {
    song: Timeline,
    audio: Option<PathBuf>,
    player: Option<(MixerDeviceSink, Player)>,
    error: Option<String>,
}

impl Viewer {
    fn play(&mut self) -> Result<()> {
        if let Some((_, p)) = &self.player
            && !p.empty()
        {
            if p.is_paused() {
                p.play()
            } else {
                p.pause()
            }
            return Ok(());
        }
        let file = File::open(self.audio.as_ref().context("no preview")?)?;
        let device = DeviceSinkBuilder::open_default_sink()?;
        let player = rodio::play(device.mixer(), BufReader::new(file))?;
        self.player = Some((device, player));
        Ok(())
    }
}

fn label(text: impl Into<SharedString>, color: u32) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(color))
        .child(text.into())
}

fn grid(seconds: f32, ruler: bool) -> Div {
    let step = (seconds / 10.).ceil().max(1.);
    let mut layer = div().absolute().size_full();
    for i in 0..=10 {
        let s = step * i as f32;
        if s >= seconds {
            break;
        }
        let mut mark = div()
            .absolute()
            .left(relative(s / seconds))
            .h_full()
            .border_l_1()
            .border_color(rgb(EDGE));
        if ruler {
            mark =
                mark.child(label(format!("{}:{:02}", s as u32 / 60, s as u32 % 60), MUTED).ml_2());
        }
        layer = layer.child(mark);
    }
    layer
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let playing = self
            .player
            .as_ref()
            .is_some_and(|(_, p)| !p.is_paused() && !p.empty());
        if playing {
            window.request_animation_frame();
        }
        let time = self
            .player
            .as_ref()
            .map_or(0., |(_, p)| p.get_pos().as_secs_f32());
        let song = &self.song;
        let span = song.seconds.ceil().max(1.);
        let mut controls = div().flex().items_center().gap_3();
        if self.audio.is_some() {
            controls = controls
                .child(label(
                    format!("{:02}:{:05.2}", time as u32 / 60, time % 60.),
                    0xe1e6ed,
                ))
                .child(
                    div()
                        .id("stop")
                        .cursor_pointer()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .bg(rgb(EDGE))
                        .hover(|d| d.bg(rgb(0x414754)))
                        .child("Reset")
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.player = None;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .id("play")
                        .cursor_pointer()
                        .px_5()
                        .py_2()
                        .rounded_md()
                        .bg(rgb(COLORS[0]))
                        .text_color(rgb(0x102c26))
                        .hover(|d| d.bg(rgb(0x93ecd1)))
                        .child(if playing { "Pause" } else { "Play" })
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.error = v.play().err().map(|e| e.to_string());
                            cx.notify();
                        })),
                );
        } else {
            controls = controls.child(label("No preview attached", MUTED));
        }
        let mut list = div().id("lanes").flex_1().overflow_y_scroll();
        for (i, lane) in song.lanes.iter().enumerate() {
            let color = COLORS[i % COLORS.len()];
            let mut roll = div()
                .relative()
                .flex_1()
                .h_full()
                .overflow_hidden()
                .bg(rgb(0x1b1e25))
                .child(grid(span, false));
            for item in &lane.items {
                let block = div()
                    .absolute()
                    .left(relative(item.start / span))
                    .w(relative(item.duration / span))
                    .min_w(px(2.))
                    .bg(rgb(color))
                    .rounded(px(1.5));
                roll = roll.child(if let Some(p) = item.pitch {
                    block
                        .top(relative(0.83 - p * 0.71))
                        .h(px(5.))
                        .opacity(0.42 + 0.58 * item.velocity)
                } else {
                    block.top(relative(0.12)).h(relative(0.76)).opacity(0.32)
                });
            }
            if time > 0. {
                roll = roll.child(
                    div()
                        .absolute()
                        .left(relative(time / span))
                        .w(px(1.))
                        .h_full()
                        .bg(rgb(0xffffff)),
                );
            }
            list = list.child(
                div()
                    .flex()
                    .h(px(96.))
                    .border_b_1()
                    .border_color(rgb(EDGE))
                    .child(
                        div()
                            .w(px(205.))
                            .flex()
                            .flex_col()
                            .justify_center()
                            .pl_4()
                            .gap_2()
                            .border_l_2()
                            .border_color(rgb(color))
                            .child(label(
                                format!("{:02}    CH {}{}", i + 1, lane.channel + 1, lane.devices),
                                color,
                            ))
                            .child(div().truncate().child(lane.name.clone()))
                            .child(label(
                                format!("{} notes   ·   {} audio", lane.notes, lane.clips),
                                MUTED,
                            )),
                    )
                    .child(roll),
            );
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x13161c))
            .text_color(rgb(0xeff1f5))
            .text_size(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_6()
                    .py_5()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(label("AGENT DAW    /    REVIEW", COLORS[0]))
                            .child(div().text_size(px(24.)).child(song.name.clone())),
                    )
                    .child(controls),
            )
            .child(
                div()
                    .h(px(32.))
                    .flex()
                    .border_b_1()
                    .border_color(rgb(EDGE))
                    .child(
                        label(format!("{} TRACKS", song.lanes.len()), MUTED)
                            .w(px(205.))
                            .pl_5(),
                    )
                    .child(div().relative().flex_1().h_full().child(grid(span, true))),
            )
            .child(list)
            .child(
                label(
                    self.error.clone().unwrap_or_else(|| {
                        format!("Read only     /     {:.2} s     /     48 kHz", song.seconds)
                    }),
                    if self.error.is_some() {
                        0xfc927f
                    } else {
                        MUTED
                    },
                )
                .p_4()
                .border_t_1()
                .border_color(rgb(EDGE)),
            )
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let path = PathBuf::from(
        args.next()
            .context("usage: daw-viewer PROJECT [PREVIEW.wav]")?,
    );
    let audio = args.next().map(PathBuf::from);
    let song = Timeline::new(&daw_project::open(&path)?);
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1080.), px(640.)),
                    cx,
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Agent DAW".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |_, cx| {
                cx.new(|_| Viewer {
                    song,
                    audio,
                    player: None,
                    error: None,
                })
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    Ok(())
}
