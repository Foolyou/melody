use super::*;
pub(super) struct Palette {
    pub base: Hsla,
    pub ink: Hsla,
    pub soft: Hsla,
    pub accent: Hsla,
    pub tint: Hsla,
    pub line: Hsla,
    pub field: Hsla,
    pub danger: Hsla,
    edge: Hsla,
    hover: Hsla,
    pressed: Hsla,
}

fn colors(dim: bool) -> [u32; 11] {
    if dim {
        [
            0x141d1c, 0xf0f5f3, 0xb6c9c3, 0x8ae5cc, 0x1f4138, 0x38534b, 0x202d2a, 0xffb3a5,
            0x74a393, 0xa7f1df, 0x65c3ac,
        ]
    } else {
        [
            0xf7f9f8, 0x162824, 0x4d625e, 0x075f50, 0xdcefe8, 0xd3dfda, 0xffffff, 0x9f321c,
            0x64837b, 0x0a6855, 0x064b41,
        ]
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
    Palette {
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
            view()
                .bg(rgb(0x09664f))
                .rounded(px(10.))
                .w(px(36.))
                .h(px(36.))
                .justify_center()
                .items_center()
                .child(
                    text("♫")
                        .accessible(false)
                        .text_color(rgb(0xffffff))
                        .text_size(px(24.)),
                ),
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
        .rounded(px(14.))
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
        .bg(if primary { p.accent } else { p.tint })
        .border_1()
        .border_color(if primary { p.accent } else { p.edge })
        .cursor_pointer()
        .items_center()
        .justify_center()
        .focusable(true)
        .role(AccessibilityRole::Button)
        .label(label.to_owned())
        .hover(move |s| s.bg(if primary { p.hover } else { p.field }))
        .active(move |s| s.bg(if primary { p.pressed } else { p.base }))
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
                .text_color(if primary { p.base } else { p.accent }),
        )
}
pub(super) fn tab(label: &str, selected: bool, press: impl Fn() + 'static) -> View {
    let p = palette();
    view()
        .min_h(px(42.))
        .px_2()
        .py_2()
        .rounded(px(8.))
        .bg(if selected { p.tint } else { p.base })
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
pub(super) fn link(label: &str, press: impl Fn() + 'static) -> View {
    tab(label, false, press)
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

pub(super) fn field(a: Ui, s: Signal<String>, placeholder: &'static str, secure: bool) -> View {
    let p = palette();
    view()
        .w_full()
        .gap_1()
        .child(help(placeholder).accessible(false))
        .child(
            text_input(placeholder)
                .w_full()
                .min_h(px(46.))
                .px_3()
                .py_2()
                .masked(secure)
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
                }),
        )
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
