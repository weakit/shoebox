use gpui::{prelude::*, *};
struct Hello;
impl Render for Hello {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(0x0b0b10)).text_color(rgb(0xffffff)).child("shoebox")
    }
}
fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        cx.open_window(WindowOptions::default(), |_, cx| cx.new(|_| Hello)).detach_and_log_err(cx);
        cx.activate(true);
    });
}
