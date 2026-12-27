use crate::views::theme::{self, c, ca};
use gpui::{
    BoxShadow, Div, FontWeight, IntoElement, ParentElement, SharedString, Stateful, Styled, div,
    point, prelude::*, px,
};

#[allow(dead_code)]
fn top_highlight_p(pal: theme::Palette) -> BoxShadow {
    BoxShadow {
        color: ca(0xFFFFFF, pal.highlight_alpha).into(),
        offset: point(px(0.), px(1.)),
        blur_radius: px(0.),
        spread_radius: px(0.),
        inset: true,
    }
}

pub const SIDEBAR_WIDTH: f32 = 312.0;
#[allow(dead_code)]
pub const SIDEBAR_PAD_X: f32 = 24.0;

/// Тонкий горизонтальный разделитель
#[allow(dead_code)]
pub fn hairline() -> Div {
    hairline_p(theme::Palette::dark())
}

pub fn hairline_p(pal: theme::Palette) -> Div {
    div().w_full().h(px(1.)).bg(c(pal.hairline))
}

/// Компактный бейдж / счётчик
#[allow(dead_code)]
pub fn badge(label: impl Into<SharedString>) -> Div {
    badge_p(label, theme::Palette::dark())
}

pub fn badge_p(label: impl Into<SharedString>, pal: theme::Palette) -> Div {
    div()
        .px_1p5()
        .py_0p5()
        .rounded(px(theme::RADIUS_SM))
        .bg(c(pal.bg_elevated))
        .border_1()
        .border_color(c(pal.hairline))
        .text_xs()
        .text_color(c(pal.text_secondary))
        .child(label.into())
}

/// Вторичная графитовая кнопка (единая высота CONTROL_H, радиус RADIUS_CONTROL)
#[allow(dead_code)]
pub fn button(id: impl Into<SharedString>) -> Stateful<Div> {
    button_p(id, theme::Palette::dark())
}

/// Вторичная кнопка V1 (строго квадратная RADIUS_CONTROL, без теней)
pub fn button_p(id: impl Into<SharedString>, pal: theme::Palette) -> Stateful<Div> {
    button_styled(id, pal, false)
}

/// Вторичная кнопка: `v2 = false` (квадратная V1) | `v2 = true` (круглая пилюля V2 с тенью)
pub fn button_styled(
    id: impl Into<SharedString>,
    pal: theme::Palette,
    v2: bool,
) -> Stateful<Div> {
    let mut el = div()
        .id(id.into())
        .h(px(theme::CONTROL_H))
        .px_3()
        .flex()
        .items_center()
        .border_1()
        .text_xs()
        .cursor_pointer();
    if v2 {
        el = el
            .px_3p5()
            .rounded(px(theme::V2_RADIUS_CONTROL))
            .bg(if pal.is_light {
                c(0xFFFFFF)
            } else {
                c(pal.bg_elevated)
            })
            .border_color(if pal.is_light {
                ca(0x18181B, 22)
            } else {
                ca(0xFFFFFF, 20)
            })
            .hover(move |s| {
                s.bg(c(pal.bg_elevated_hover))
                    .border_color(if pal.is_light {
                        ca(0x18181B, 36)
                    } else {
                        ca(0xFFFFFF, 34)
                    })
            })
            .font_weight(FontWeight::MEDIUM);
    } else {
        el = el
            .rounded(px(theme::RADIUS_CONTROL))
            .bg(c(pal.bg_elevated))
            .border_color(c(pal.hairline_strong))
            .hover(move |s| {
                s.bg(c(pal.bg_elevated_hover))
                    .border_color(c(pal.text_muted))
            });
    }
    el
}

/// Контейнер для сегментного переключателя
#[allow(dead_code)]
pub fn segment_group() -> Div {
    segment_group_p(theme::Palette::dark())
}

/// Контейнер для сегментного переключателя V1 (квадратный с рамкой)
#[allow(dead_code)]
pub fn segment_group_p(pal: theme::Palette) -> Div {
    segment_group_styled(pal, false)
}

/// Контейнер для сегментного переключателя: `v2 = false` (квадратный V1) | `v2 = true` (трек-пилюля V2)
pub fn segment_group_styled(pal: theme::Palette, v2: bool) -> Div {
    if v2 {
        div()
            .flex()
            .items_center()
            .gap_0p5()
            .p(px(2.))
            .rounded(px(theme::V2_RADIUS_CONTROL))
            .bg(if pal.is_light {
                ca(0x18181B, 14)
            } else {
                ca(0xFFFFFF, 12)
            })
    } else {
        div()
            .flex()
            .rounded(px(theme::RADIUS_CONTROL))
            .border_1()
            .border_color(c(pal.hairline_strong))
            .overflow_hidden()
    }
}

/// Элемент сегментного переключателя (единая высота SEGMENT_H)
#[allow(dead_code)]
pub fn segment_item(
    id: impl Into<SharedString>,
    label: String,
    active: bool,
    is_left: bool,
    is_right: bool,
) -> Stateful<Div> {
    segment_item_p(id, label, active, is_left, is_right, theme::Palette::dark())
}

/// Элемент сегментного переключателя V1 (квадратный с разделителем)
pub fn segment_item_p(
    id: impl Into<SharedString>,
    label: String,
    active: bool,
    is_left: bool,
    is_right: bool,
    pal: theme::Palette,
) -> Stateful<Div> {
    segment_item_styled(id, label, active, is_left, is_right, pal, false)
}

/// Элемент сегментного переключателя: `v2 = false` (V1 квадратный) | `v2 = true` (V2 пилюля с тенью)
pub fn segment_item_styled(
    id: impl Into<SharedString>,
    label: String,
    active: bool,
    is_left: bool,
    is_right: bool,
    pal: theme::Palette,
    v2: bool,
) -> Stateful<Div> {
    if v2 {
        let active_bg = if pal.is_light { 0xFFFFFF } else { 0x3A3A44 };
        let mut el = div()
            .id(id.into())
            .h(px(24.))
            .px_3()
            .rounded(px(theme::V2_RADIUS_INNER))
            .flex()
            .items_center()
            .justify_center()
            .bg(if active {
                c(active_bg)
            } else {
                ca(0x000000, 0)
            })
            .hover(move |s| {
                if active {
                    s
                } else {
                    s.bg(if pal.is_light {
                        ca(0xFFFFFF, 130)
                    } else {
                        ca(0xFFFFFF, 18)
                    })
                    .text_color(c(pal.text_primary))
                }
            })
            .text_xs()
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
            .text_color(if active {
                c(pal.text_primary)
            } else {
                c(pal.text_secondary)
            })
            .cursor_pointer()
            .child(label);
        if active && theme::RICH_UI {
            el = el.shadow(theme::shadow_control(pal));
        }
        el
    } else {
        let mut el = div()
            .id(id.into())
            .h(px(theme::SEGMENT_H))
            .px_3()
            .flex()
            .items_center()
            .justify_center()
            .bg(if active {
                c(pal.segment_active_bg)
            } else {
                c(pal.segment_inactive_bg)
            })
            .hover(move |s| {
                if active {
                    s
                } else {
                    s.bg(c(pal.bg_elevated_hover))
                }
            })
            .text_xs()
            .font_weight(if active {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            })
            .text_color(if active {
                c(pal.segment_active_fg)
            } else {
                c(pal.text_secondary)
            })
            .cursor_pointer()
            .child(label);
        if is_left {
            el = el.rounded_l(px(theme::RADIUS_INNER));
        } else {
            el = el.border_l_1().border_color(c(pal.hairline));
        }
        if is_right {
            el = el.rounded_r(px(theme::RADIUS_INNER));
        }
        el
    }
}

/// Заголовок секции
#[allow(dead_code)]
pub fn section_label(text: impl Into<SharedString>) -> Div {
    section_label_p(text, theme::Palette::dark())
}

#[allow(dead_code)]
pub fn section_label_p(text: impl Into<SharedString>, pal: theme::Palette) -> Div {
    div()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(c(pal.text_muted))
        .child(text.into())
}

/// Строка «подпись — значение»
#[allow(dead_code)]
pub fn row_header(label: &str, value: String) -> Div {
    div()
        .flex()
        .justify_between()
        .items_center()
        .child(
            div()
                .text_xs()
                .text_color(c(theme::TEXT_SECONDARY))
                .child(label.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(c(theme::TEXT_PRIMARY))
                .child(value),
        )
}

/// Статус подключения с цветной точкой
#[allow(dead_code)]
pub fn status_dot(connected: bool, label: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .text_xs()
        .text_color(if connected {
            c(theme::TEXT_SECONDARY)
        } else {
            c(theme::TEXT_MUTED)
        })
        .child(
            div()
                .size(px(6.))
                .rounded_full()
                .bg(c(if connected {
                    theme::STATUS_ONLINE
                } else {
                    theme::STATUS_OFFLINE
                })),
        )
        .child(label)
}

/// Стандартная левая панель (как на экране устройства и в настройках)
#[allow(dead_code)]
pub fn sidebar() -> Div {
    sidebar_p(theme::Palette::dark())
}

pub fn sidebar_p(pal: theme::Palette) -> Div {
    let mut el = div()
        .w(px(SIDEBAR_WIDTH))
        .bg(c(pal.bg_inspector))
        .border_r_1()
        .border_color(c(pal.hairline))
        .flex()
        .flex_col();
    if theme::RICH_UI {
        el = el.shadow(vec![BoxShadow {
            color: ca(0xFFFFFF, if pal.is_light { 180 } else { 10 }).into(),
            offset: point(px(1.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(0.),
            inset: true,
        }]);
    }
    el
}
