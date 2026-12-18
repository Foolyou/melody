use super::*;
use nsh_core::element::ImageSrc;
pub(super) struct Palette {
    pub base: Hsla,
    pub ink: Hsla,
    pub soft: Hsla,
    pub accent: Hsla,
    pub tint: Hsla,
    pub line: Hsla,
    pub field: Hsla,
    pub danger: Hsla,
    pub edge: Hsla,
    pub bar: Hsla,
    pub amber: Hsla,
    pub amber_bg: Hsla,
    pub info: Hsla,
    pub info_bg: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
}

fn colors(dim: bool) -> [u32; 11] {
    if dim {
        [
            0x151920, 0xf3f5f8, 0xb8c3d2, 0x7adebd, 0x2d3745, 0x394350, 0x1b2028, 0xffb5ae,
            0x8292a5, 0x9beace, 0x5fbfa1,
        ]
    } else {
        [
            0xf6f7f9, 0x171d27, 0x536172, 0x08654f, 0xe8edf1, 0xdee4ea, 0xffffff, 0xa32922,
            0x778497, 0x075a46, 0x043e33,
        ]
    }
}

fn status_colors(dim: bool) -> [u32; 5] {
    if dim {
        [0x11151c, 0xffce80, 0x492d10, 0xb2c9ff, 0x233755]
    } else {
        [0xf0f2f5, 0x904200, 0xfff4de, 0x214ca8, 0xecf2ff]
    }
}

pub(super) fn palette() -> Palette {
    let [
        base,
        ink,
        soft,
        accent,
        tint,
        line,
        field,
        danger,
        edge,
        hover,
        pressed,
    ] = colors(dark());
    let [bar, amber, amber_bg, info, info_bg] = status_colors(dark());
    Palette {
        bar: rgb(bar).into(),
        amber: rgb(amber).into(),
        amber_bg: rgb(amber_bg).into(),
        info: rgb(info).into(),
        info_bg: rgb(info_bg).into(),
        base: rgb(base).into(),
        ink: rgb(ink).into(),
        soft: rgb(soft).into(),
        accent: rgb(accent).into(),
        tint: rgb(tint).into(),
        line: rgb(line).into(),
        field: rgb(field).into(),
        danger: rgb(danger).into(),
        edge: rgb(edge).into(),
        hover: rgb(hover).into(),
        pressed: rgb(pressed).into(),
    }
}
pub(super) fn brand() -> View {
    view()
        .flex_row()
        .gap_2()
        .items_center()
        .child(
            svg(ImageSrc::svg_markup(include_str!("../assets/Note.svg")))
                .w(px(32.))
                .h(px(32.))
                .rounded(px(9.))
                .overflow_hidden()
                .accessible(false),
        )
        .child(
            text("Melody")
                .font_weight(FontWeight::BOLD)
                .text_color(palette().ink)
                .text_size(px(20.)),
        )
}
pub(super) fn title(s: impl Into<String>) -> Text {
    text(s.into())
        .text_size(px(22.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(palette().ink)
}
pub(super) fn body(s: impl Into<String>) -> Text {
    text(s.into()).text_size(px(16.)).text_color(palette().ink)
}
pub(super) fn help(s: impl Into<String>) -> Text {
    text(s.into()).text_size(px(14.)).text_color(palette().soft)
}
pub(super) fn sub(s: impl Into<String>) -> Text {
    text(s.into())
        .text_size(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(palette().accent)
}
pub(super) fn panel() -> View {
    view()
        .w_full()
        .rounded(px(12.))
        .border_1()
        .border_color(palette().line)
        .bg(palette().field)
        .p_4()
        .gap_3()
}
pub(super) fn row() -> View {
    view().flex_row().items_center().gap_2()
}
pub(super) fn button(label: &str, primary: bool, press: impl Fn() + 'static) -> View {
    let p = palette();
    view()
        .min_h(px(44.))
        .px_3()
        .py_2()
        .rounded(px(9.))
        .bg(if primary { p.accent } else { p.field })
        .border_1()
        .border_color(if primary { p.accent } else { p.edge })
        .cursor_pointer()
        .items_center()
        .justify_center()
        .focusable(true)
        .role(AccessibilityRole::Button)
        .label(label.to_owned())
        .hover(move |s| s.bg(if primary { p.hover } else { p.base }))
        .active(move |s| s.bg(if primary { p.pressed } else { p.tint }))
        .focus_visible(move |s| {
            s.outline(px(2.))
                .outline_offset(px(-4.))
                .outline_color(if primary { p.base } else { p.accent })
        })
        .on_press(press)
        .child(
            text(label.to_owned())
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if primary { p.base } else { p.ink }),
        )
}
pub(super) fn tab(label: &str, selected: bool, press: impl Fn() + 'static) -> View {
    let p = palette();
    view()
        .min_h(px(42.))
        .px_2()
        .py_2()
        .rounded(px(8.))
        .bg(if selected { p.tint } else { p.field })
        .border_1()
        .border_color(if selected { p.edge } else { p.line })
        .cursor_pointer()
        .items_center()
        .justify_center()
        .focusable(true)
        .role(AccessibilityRole::Button)
        .label(label.to_owned())
        .accessibility_state(nsh_core::AccessibilityState {
            selected,
            ..Default::default()
        })
        .hover(move |s| s.bg(p.tint))
        .active(move |s| s.bg(p.field))
        .focus_visible(move |s| {
            s.bg(p.tint)
                .outline(px(2.))
                .outline_offset(px(-2.))
                .outline_color(p.accent)
        })
        .on_press(press)
        .child(
            text(label.to_owned())
                .text_size(px(14.))
                .font_weight(if selected {
                    FontWeight::BOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if selected { p.accent } else { p.ink }),
        )
}
pub(super) fn target_size() -> f32 {
    if cfg!(any(target_os = "ios", target_os = "android")) {
        48.
    } else {
        36.
    }
}

pub(super) fn small(s: impl Into<String>) -> Text {
    text(s.into()).text_size(px(13.)).text_color(palette().soft)
}

pub(super) fn heading(s: impl Into<String>) -> Text {
    text(s.into())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(15.))
        .text_color(palette().ink)
}

pub(super) fn hairline() -> View {
    view()
        .w_full()
        .h(px(1.))
        .flex_shrink_0()
        .bg(palette().line)
        .accessible(false)
}

pub(super) fn interactive(label: &str, selected: bool, press: impl Fn() + 'static) -> View {
    let p = palette();
    view()
        .min_h(px(target_size()))
        .rounded(px(8.))
        .cursor_pointer()
        .focusable(true)
        .role(AccessibilityRole::Button)
        .label(label.to_owned())
        .accessibility_state(nsh_core::AccessibilityState {
            selected,
            ..Default::default()
        })
        .hover(move |s| s.bg(p.tint))
        .active(move |s| {
            s.bg(p.line)
                .outline(px(1.))
                .outline_offset(px(-1.))
                .outline_color(p.edge)
        })
        .focus_visible(move |s| {
            s.bg(p.tint)
                .outline(px(2.))
                .outline_offset(px(-2.))
                .outline_color(p.accent)
        })
        .on_press(press)
}

pub(super) fn tool(symbol: Icon, label: &str, press: impl Fn() + 'static) -> View {
    let p = palette();
    interactive(label, false, press)
        .w(px(target_size()))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .child(icon(symbol, 18., p.soft))
}

pub(super) fn command(
    symbol: Icon,
    label: &str,
    primary: bool,
    press: impl Fn() + 'static,
) -> View {
    let p = palette();
    let ink = if primary { p.base } else { p.ink };
    interactive(label, false, press)
        .flex_row()
        .gap_2()
        .px_3()
        .py_2()
        .min_h(px(target_size().max(40.)))
        .items_center()
        .justify_center()
        .border_1()
        .border_color(if primary { p.accent } else { p.edge })
        .bg(if primary { p.accent } else { p.field })
        .hover(move |s| s.bg(if primary { p.hover } else { p.base }))
        .active(move |s| s.bg(if primary { p.pressed } else { p.tint }))
        .focus_visible(move |s| {
            s.bg(if primary { p.accent } else { p.field })
                .outline(px(2.))
                .outline_offset(px(-4.))
                .outline_color(if primary { p.base } else { p.accent })
        })
        .child(icon(symbol, 17., ink))
        .child(
            text(label.to_owned())
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(14.))
                .text_color(ink),
        )
}

pub(super) fn nav(symbol: Icon, label: &str, active: bool, press: impl Fn() + 'static) -> View {
    let p = palette();
    let mut cell = interactive(label, active, press)
        .flex_row()
        .items_center()
        .gap_2()
        .min_h(px(target_size().max(40.)))
        .pr_3();
    if active {
        cell = cell.bg(p.tint).child(
            view()
                .w(px(3.))
                .h(px(22.))
                .rounded(px(2.))
                .bg(p.accent)
                .accessible(false),
        );
    } else {
        cell = cell.pl(px(11.));
    }
    cell.child(icon(symbol, 18., if active { p.accent } else { p.soft }))
        .child(
            text(label.to_owned())
                .flex_1()
                .truncate()
                .text_size(px(15.))
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(p.ink),
        )
}

pub(super) fn counter(count: usize) -> View {
    let p = palette();
    view()
        .min_w(px(22.))
        .h(px(22.))
        .px_1()
        .rounded(px(12.))
        .items_center()
        .justify_center()
        .bg(p.ink)
        .child(
            text(if count > 99 {
                "99+".into()
            } else {
                count.to_string()
            })
            .text_size(px(12.))
            .font_weight(FontWeight::BOLD)
            .text_color(p.field),
        )
}
pub(super) fn segment(symbol: Icon, label: &str, chosen: bool, press: impl Fn() + 'static) -> View {
    let p = palette();
    let mut cell = interactive(label, chosen, press)
        .flex_row()
        .role(AccessibilityRole::Tab)
        .flex_1()
        .gap_1()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .min_h(px(if cfg!(windows) { 32. } else { 48. }))
        .border_1()
        .border_color(if chosen { p.edge } else { p.tint });
    if chosen {
        cell = cell.bg(p.field);
    }
    cell.child(icon(symbol, 16., if chosen { p.accent } else { p.soft }))
        .child(
            text(label.to_owned())
                .text_size(px(14.))
                .font_weight(if chosen {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if chosen { p.ink } else { p.soft }),
        )
}

pub(super) fn link(label: &str, press: impl Fn() + 'static) -> View {
    interactive(label, false, press)
        .px_2()
        .py_1()
        .items_center()
        .justify_center()
        .child(
            text(label.to_owned())
                .text_color(palette().accent)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(14.)),
        )
}
pub(super) fn form_scroll() -> Scroll {
    if cfg!(target_os = "ios") {
        scroll().keyboard_taps(nsh_core::KeyboardTaps::Handled)
    } else {
        scroll()
    }
}
pub(super) fn text_input(placeholder: &'static str) -> Input {
    let input = nsh_core::element::input().placeholder(placeholder);
    #[cfg(not(target_os = "android"))]
    let input = input.label(placeholder.to_string());
    input
}

#[derive(Clone, Copy)]
pub(super) enum FieldKind {
    Text,
    MasterPassword,
    Invitation,
    ServerAddress,
}

pub(super) fn field(a: Ui, s: Signal<String>, placeholder: &'static str, kind: FieldKind) -> View {
    form_field(a, s, placeholder, kind, None::<fn()>)
}
pub(super) fn form_field(
    a: Ui,
    s: Signal<String>,
    placeholder: &'static str,
    kind: FieldKind,
    submit: Option<impl Fn() + 'static>,
) -> View {
    let p = palette();
    let input = text_input(placeholder);
    #[cfg(target_os = "ios")]
    let input = match kind {
        FieldKind::Invitation => input.auto_fill(nsh_core::AutoFill::OneTimeCode),
        FieldKind::ServerAddress => input
            .keyboard_type(nsh_core::KeyboardType::Url)
            .auto_capitalize(nsh_core::AutoCapitalize::None)
            .auto_fill(nsh_core::AutoFill::Off),
        FieldKind::MasterPassword | FieldKind::Text => input,
    };
    #[cfg(not(target_os = "android"))]
    let input = input.placeholder("");
    let input = input
        .w_full()
        .min_h(px(46.))
        .px_3()
        .py_2()
        .masked(matches!(
            kind,
            FieldKind::MasterPassword | FieldKind::Invitation
        ))
        .rounded(px(9.))
        .border_1()
        .border_color(p.soft)
        .focus_visible(move |s| {
            s.outline(px(2.))
                .outline_offset(px(1.))
                .outline_color(p.accent)
        })
        .bg(p.field)
        .placeholder_color(p.soft)
        .text_size(px(16.))
        .text_color(p.ink)
        .value(move || s.get())
        .auto_correct(false)
        .on_change(move |v: &str| {
            a.bus.touch();
            s.set(v.to_owned())
        });
    let input = if let Some(submit) = submit {
        input.on_submit(move |_: &str| submit())
    } else {
        input
    };
    view()
        .w_full()
        .gap_1()
        .child(help(placeholder).accessible(false))
        .child(input)
}

pub(super) struct Review {
    pub key: String,
    pub target: String,
    pub effect: &'static str,
    pub confirm: &'static str,
}
impl Review {
    pub fn show(self, a: Ui, label: &str, apply: impl Fn() + 'static) -> View {
        let open = a.confirmation.get() == self.key;
        let compact = a.compact.get();
        let size = move |v: View| {
            if compact {
                v.w_full()
            } else {
                v.min_w(px(148.))
            }
        };
        let mut group = view().items_start().gap_2();
        if !open {
            return group.child(size(button(label, false, move || {
                a.confirmation.set(self.key.clone())
            })));
        }
        group = group.child(size(button(a.t("取消", "Cancel"), false, move || {
            a.confirmation.set(String::new())
        })));
        let p = palette();
        group.child(
            panel()
                .border_color(p.edge)
                .child(heading(self.target))
                .child(help(self.effect).text_color(p.ink))
                .child(
                    view().items_end().child(size(
                        interactive(self.confirm, false, move || {
                            if a.take_review(&self.key) {
                                apply()
                            }
                        })
                        .min_h(px(44.))
                        .px_3()
                        .py_2()
                        .rounded(px(9.))
                        .items_center()
                        .justify_center()
                        .border_1()
                        .border_color(p.danger)
                        .child(
                            body(self.confirm)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.danger),
                        ),
                    )),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::colors;
    fn luminance(value: u32) -> f64 {
        let linear = |c: u32| {
            let component = f64::from(c & 255) / 255.;
            if component <= 0.04045 {
                component / 12.92
            } else {
                ((component + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(value >> 16) + 0.7152 * linear(value >> 8) + 0.0722 * linear(value)
    }
    fn check(a: u32, b: u32, min: f64) {
        let (x, y) = (luminance(a), luminance(b));
        let ratio = (x.max(y) + 0.05) / (x.min(y) + 0.05);
        assert!(
            ratio >= min,
            "#{a:06x} on #{b:06x} measured {ratio:.3}, minimum {min}"
        );
    }
    #[test]
    fn text_states_borders_and_focus_contrast_in_both_themes() {
        for dark in [false, true] {
            let [
                base,
                ink,
                soft,
                accent,
                tint,
                _,
                field,
                danger,
                edge,
                hover,
                pressed,
            ] = colors(dark);
            let [bar, amber, amber_bg, info, info_bg] = super::status_colors(dark);
            check(ink, bar, 4.5);
            check(soft, bar, 4.5);
            check(amber, amber_bg, 4.5);
            check(amber, base, 4.5);
            check(amber, field, 4.5);
            check(info, info_bg, 4.5);
            check(info, field, 4.5);
            for surface in [base, field, tint] {
                for text in [ink, soft, accent, danger] {
                    check(text, surface, 4.5);
                }
                for boundary in [soft, accent, edge] {
                    check(boundary, surface, 3.0);
                }
            }
            for fill in [accent, hover, pressed] {
                check(base, fill, 4.5);
            }
        }
    }
}
