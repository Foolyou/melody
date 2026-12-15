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
}
pub(super) fn palette() -> Palette {
    let [base, ink, soft, accent, tint, line, field, danger] = if dark() {
        [
            0x141d1c, 0xf0f5f3, 0xb6c9c3, 0x8ae5cc, 0x1f4138, 0x38534b, 0x202d2a, 0xffb3a5,
        ]
    } else {
        [
            0xf7f9f8, 0x162824, 0x4d625e, 0x075f50, 0xdcefe8, 0xd3dfda, 0xffffff, 0x9f321c,
        ]
    };
    Palette {
        base: rgb(base).into(),
        ink: rgb(ink).into(),
        soft: rgb(soft).into(),
        accent: rgb(accent).into(),
        tint: rgb(tint).into(),
        line: rgb(line).into(),
        field: rgb(field).into(),
        danger: rgb(danger).into(),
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
                .child(text("♫").text_color(rgb(0xffffff)).text_size(px(24.))),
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
        .bg(if primary {
            rgb(0x076453).into()
        } else {
            p.tint
        })
        .cursor_pointer()
        .items_center()
        .justify_center()
        .focusable(true)
        .role(AccessibilityRole::Button)
        .label(label.to_owned())
        .hover(|s| s.opacity(0.89))
        .active(|s| s.opacity(0.72))
        .on_press(press)
        .child(
            text(label.to_owned())
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if primary {
                    rgb(0xffffff).into()
                } else {
                    p.accent
                }),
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
        .active(|s| s.opacity(0.7))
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
pub(super) fn field(a: Ui, s: Signal<String>, placeholder: &'static str, secure: bool) -> View {
    let p = palette();
    view().w_full().gap_1().child(help(placeholder)).child(
        nsh_core::element::input()
            .w_full()
            .min_h(px(46.))
            .px_3()
            .py_2()
            .label(placeholder.to_string())
            .masked(secure)
            .rounded(px(9.))
            .border_1()
            .border_color(p.soft)
            .bg(p.field)
            .placeholder(placeholder)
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
