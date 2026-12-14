extern crate gpui_kit as gpui;
use anyhow::{Context as _, Result};
use daw_viewer_core::{Timeline, clock, ruler_step, seek_seconds};
use gpui_kit::*;
use std::{path::PathBuf, rc::Rc};
mod transport;
use transport::{Transport, waveform};
const SIDEBAR: f32 = 205.;

const COLORS: [u32; 6] = [0x70dfc0, 0xac9aff, 0xf2b67b, 0x69b6fa, 0xe98da6, 0xc3d77d];
const MUTED: u32 = 0x939daa;
const EDGE: u32 = 0x30353f;

struct Viewer {
    song: Timeline,
    transport: Transport,
    error: Option<String>,
    peaks: Rc<Vec<f32>>,
    focus: FocusHandle,
}

#[derive(Clone, Copy)]
enum Command {
    Reset,
    Toggle,
    Jump(f32),
}

impl Viewer {
    fn new(
        song: Timeline,
        audio: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut transport = Transport::new(song.seconds, audio);
        let mut error = None;
        if transport.attached() {
            match transport.load() {
                Ok(source) => {
                    let job = cx
                        .background_executor()
                        .spawn(async move { waveform(source) });
                    cx.spawn(async move |this, cx| {
                        let peaks = job.await;
                        let _ = this.update(cx, |v, cx| {
                            v.peaks = Rc::new(peaks);
                            cx.notify();
                        });
                    })
                    .detach();
                }
                Err(e) => error = Some(e.to_string()),
            }
        }
        Self {
            song,
            transport,
            error,
            peaks: Rc::default(),
            focus,
        }
    }

    fn command(&mut self, command: Command, cx: &mut Context<Self>) {
        if self.transport.dragging() {
            return;
        }
        let result = match command {
            Command::Toggle if self.transport.attached() => self.transport.toggle(),
            Command::Toggle => return,
            Command::Reset => {
                self.transport.reset();
                Ok(())
            }
            Command::Jump(delta) => self.transport.jump(delta),
        };
        self.error = result.err().map(|e| e.to_string());
        cx.notify();
    }

    fn button(
        &self,
        caption: &'static str,
        command: Command,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let primary = matches!(command, Command::Toggle);
        div()
            .id(caption)
            .cursor_pointer()
            .flex()
            .justify_center()
            .items_center()
            .w(px(if primary { 78. } else { 60. }))
            .h(px(34.))
            .rounded_md()
            .text_size(px(13.))
            .bg(rgb(if primary { COLORS[0] } else { EDGE }))
            .text_color(rgb(if primary { 0x102c26 } else { 0xe2e7ee }))
            .hover(move |d| d.bg(rgb(if primary { 0x93ecd1 } else { 0x414754 })))
            .child(caption)
            .on_click(cx.listener(move |v, _, window, cx| {
                window.focus(&v.focus, cx);
                v.command(command, cx);
            }))
    }

    fn span(&self) -> f32 {
        self.song.seconds.max(self.transport.duration).max(0.001)
    }

    fn at(&self, x: Pixels, window: &Window) -> f32 {
        seek_seconds(
            f32::from(x) - SIDEBAR,
            f32::from(window.viewport_size().width) - SIDEBAR,
            self.span(),
        )
    }

    fn start_drag(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.transport.begin_drag(self.at(e.position.x, window));
        cx.notify();
    }

    fn move_drag(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.transport.dragging() && e.pressed_button == Some(MouseButton::Left) {
            self.transport.drag_to(self.at(e.position.x, window));
            cx.notify();
        }
    }

    fn finish_drag(&mut self, e: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.transport.dragging() {
            self.transport.drag_to(self.at(e.position.x, window));
            self.error = self.transport.release().err().map(|e| e.to_string());
            cx.notify();
        }
    }

    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let mods = &e.keystroke.modifiers;
        if mods.platform || mods.control || mods.alt {
            return;
        }
        let step = if mods.shift { 1. } else { 5. };
        let action = match e.keystroke.key.as_str() {
            "space" if !e.is_held => Command::Toggle,
            "left" => Command::Jump(-step),
            "right" => Command::Jump(step),
            "home" => Command::Reset,
            _ => return,
        };
        self.command(action, cx);
        cx.stop_propagation();
    }

    fn overview(&self, span: f32, time: f32, width: f32, cx: &mut Context<Self>) -> Div {
        let peaks = self.peaks.clone();
        let ratio = self.transport.duration / span;
        let fraction = time / span;
        let graph = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let width = f32::from(bounds.size.width);
                let center = bounds.origin.y + bounds.size.height * 0.5;
                let bars = (width * ratio / 3.) as usize;
                for n in 0..bars {
                    let slice = &peaks[n * peaks.len() / bars..(n + 1) * peaks.len() / bars];
                    let level = slice.iter().copied().fold(0_f32, f32::max);
                    let height = px((level.sqrt() * 40.).max(2.));
                    let x = px(n as f32 * 3.);
                    let color = if x < bounds.size.width * fraction {
                        COLORS[0]
                    } else {
                        0x62778a
                    };
                    window.paint_quad(fill(
                        Bounds::new(
                            point(bounds.origin.x + x, center - height * 0.5),
                            size(px(2.), height),
                        ),
                        rgb(color),
                    ));
                }
            },
        )
        .absolute()
        .size_full();
        div()
            .relative()
            .flex_1()
            .h_full()
            .cursor_pointer()
            .bg(rgb(0x181c23))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::start_drag))
            .child(div().relative().h(px(46.)).child(graph))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(4.))
                    .bg(rgb(EDGE))
                    .child(div().h_full().w(relative(fraction)).bg(rgb(COLORS[0])))
                    .child(
                        div()
                            .absolute()
                            .top(px(-4.))
                            .left(relative(fraction))
                            .ml(px(-6.))
                            .size(px(12.))
                            .rounded_full()
                            .bg(rgb(COLORS[0])),
                    ),
            )
            .child(
                div()
                    .relative()
                    .mt_2()
                    .h(px(24.))
                    .child(grid(span, width, true)),
            )
            .child(head(fraction))
    }
}

fn head(fraction: f32) -> Div {
    div()
        .absolute()
        .top_0()
        .left(relative(fraction))
        .ml(px(if fraction >= 1. { -2. } else { 0. }))
        .w(px(2.))
        .h_full()
        .bg(rgb(COLORS[0]))
}

fn label(text: impl Into<SharedString>, color: u32) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(color))
        .child(text.into())
}

fn grid(seconds: f32, width: f32, ruler: bool) -> Div {
    let step = ruler_step(seconds, width);
    let mut layer = div().absolute().size_full();
    for i in 0..(seconds / step as f32).ceil() as u32 {
        let s = (step * i) as f32;
        let mut mark = div()
            .absolute()
            .left(relative(s / seconds))
            .h_full()
            .border_l_1()
            .border_color(rgb(EDGE));
        if ruler && (1. - s / seconds) * width > 50. {
            mark =
                mark.child(label(format!("{}:{:02}", s as u32 / 60, s as u32 % 60), MUTED).ml_2());
        }
        layer = layer.child(mark);
    }
    layer
}

impl Render for Viewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let playing = self.transport.playing();
        if playing {
            window.request_animation_frame();
        }
        let time = self.transport.time();
        let song = &self.song;
        let span = self.span();
        let width = f32::from(window.viewport_size().width) - SIDEBAR;
        let hint = if self.transport.attached() {
            "Read only     ·     Click or drag to seek      /      Space   Play or pause      /      ← →   5 s      /      Shift + ← →   1 s"
        } else {
            "Read only     ·     No preview attached     /     Click or drag to inspect the timeline"
        };
        let overview = self.overview(span, time, width, cx);
        let overview_title = if self.transport.attached() {
            "MIX PREVIEW"
        } else {
            "SCORE ONLY"
        };
        let mut controls = div()
            .flex()
            .items_center()
            .gap_2()
            .flex_shrink_0()
            .child(
                label(clock(time), COLORS[0])
                    .text_size(px(17.))
                    .font_family("Menlo"),
            )
            .child(
                label(format!("/ {}", clock(self.transport.duration)), MUTED)
                    .font_family("Menlo")
                    .mr_2(),
            )
            .child(self.button("Reset", Command::Reset, cx))
            .child(self.button("−5 s", Command::Jump(-5.), cx));
        if self.transport.attached() {
            controls = controls.child(self.button(
                if playing { "Pause" } else { "Play" },
                Command::Toggle,
                cx,
            ));
        }
        let controls = controls.child(self.button("+5 s", Command::Jump(5.), cx));
        let mut list = div().id("lanes").flex_1().overflow_y_scroll();
        for (i, lane) in song.lanes.iter().enumerate() {
            let color = COLORS[i % COLORS.len()];
            let mut roll = div()
                .relative()
                .flex_1()
                .h_full()
                .overflow_hidden()
                .bg(rgb(0x1b1e25))
                .child(grid(span, width, false));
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
            roll = roll
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, cx.listener(Self::start_drag))
                .child(head(time / span));
            list = list.child(
                div()
                    .flex()
                    .h(px(96.))
                    .border_b_1()
                    .border_color(rgb(EDGE))
                    .child(
                        div()
                            .w(px(SIDEBAR))
                            .flex_shrink_0()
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
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_move(cx.listener(Self::move_drag))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::finish_drag))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::finish_drag))
            .bg(rgb(0x13161c))
            .text_color(rgb(0xeff1f5))
            .text_size(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_6()
                    .py_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .mr_4()
                            .gap_1()
                            .child(label("AGENT DAW    /    REVIEW", COLORS[0]))
                            .child(div().truncate().text_size(px(21.)).child(song.name.clone())),
                    )
                    .child(controls),
            )
            .child(
                div()
                    .h(px(84.))
                    .flex_shrink_0()
                    .flex()
                    .border_y_1()
                    .border_color(rgb(EDGE))
                    .child(
                        div()
                            .w(px(SIDEBAR))
                            .flex_shrink_0()
                            .pl_5()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .gap_2()
                            .child(label(overview_title, COLORS[0]))
                            .child(label(format!("{} tracks", song.lanes.len()), MUTED)),
                    )
                    .child(overview),
            )
            .child(list)
            .child(
                label(
                    self.error.clone().unwrap_or_else(|| hint.to_owned()),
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
                window_min_size: Some(size(px(720.), px(400.))),
                titlebar: Some(TitlebarOptions {
                    title: Some(format!("{} — Agent DAW", song.name).into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| Viewer::new(song, audio, window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    Ok(())
}
