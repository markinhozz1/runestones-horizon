//! Client ModScreen: list discovered runestones, travel, rename, and toggle visibility.

use crate::ids::MOD_ID;
use crate::payloads::{ClientMsg, ServerMsg};
use crate::session;
use crate::state::StoneView;
use mod_api::{ClientHost, DrawContext, Flow, IPayloadContext, ScreenView, Text};
use runestones_core::{
    MAX_NAME_LEN, PAGE_SIZE, clamp_page, clamp_selected, page_count, page_range,
};

const PANEL_W: f32 = 236.0;
const PANEL_H: f32 = 208.0;
const PANEL_PAD_X: f32 = 8.0;
const CONTENT_W: f32 = PANEL_W - PANEL_PAD_X * 2.0;
const BTN_W: f32 = 52.0;
const BTN_H: f32 = 14.0;
const ROW_H: f32 = 14.0;
const LIST_TOP: f32 = 28.0;
const PAGE_Y: f32 = 128.0;
const COST_Y: f32 = 146.0;
const BUTTON_Y: f32 = 164.0;
const NOTICE_Y: f32 = 186.0;
const RENAME_FIELD_W: f32 = 176.0 - PANEL_PAD_X - 6.0;

pub fn on_client_msg(msg: ClientMsg, _cx: &mut dyn IPayloadContext) -> Result<(), String> {
    match msg {
        ClientMsg::Open {
            stones,
            xp,
            can_global,
            prompt_rename_id,
        } => {
            let views: Vec<StoneView> = stones.into_iter().map(StoneView::from).collect();
            let _ = session::with_client(|ui| {
                ui.stones = views;
                ui.xp = xp;
                ui.can_global = can_global;
                if prompt_rename_id > 0
                    && let Some(index) = ui
                        .stones
                        .iter()
                        .position(|stone| stone.id == prompt_rename_id)
                {
                    ui.page = index / PAGE_SIZE;
                    ui.selected = index;
                    ui.rename_mode = true;
                    ui.rename_buf.clear();
                    ui.notice.clear();
                } else {
                    ui.page = clamp_page(ui.page, ui.stones.len());
                    ui.selected = clamp_selected(ui.selected, ui.page, ui.stones.len());
                    ui.rename_mode = false;
                    ui.rename_buf.clear();
                }
                ui.open_requested = true;
                ui.close_requested = false;
            });
        }
        ClientMsg::Close => {
            let _ = session::with_client(|ui| {
                ui.close_requested = true;
                ui.open_requested = false;
                ui.rename_mode = false;
                ui.rename_buf.clear();
            });
        }
        ClientMsg::Notice { text } => {
            let _ = session::with_client(|ui| ui.notice = text);
        }
    }
    Ok(())
}

pub fn client_tick(host: &mut dyn ClientHost) {
    let (open, close) = session::with_client(|ui| (ui.open_requested, ui.close_requested))
        .unwrap_or((false, false));
    if close {
        host.mod_screen_close(MOD_ID);
        let _ = session::with_client(|ui| ui.close_requested = false);
    }
    if open && host.mod_screen_open(MOD_ID) {
        let _ = session::with_client(|ui| ui.open_requested = false);
    }
    if host.mod_screen() != Some(MOD_ID) {
        let showing =
            session::with_client(|ui| !ui.stones.is_empty() && !ui.open_requested).unwrap_or(false);
        if showing {
            let _ = session::with_client(|ui| {
                ui.pending = Some(ServerMsg::Close);
                ui.stones.clear();
                ui.rename_mode = false;
                ui.rename_buf.clear();
                ui.page = 0;
            });
        }
    }
}

fn panel_origin(draw_size: [f32; 2]) -> [f32; 2] {
    [
        ((draw_size[0] - PANEL_W) * 0.5).max(4.0),
        ((draw_size[1] - PANEL_H) * 0.5).max(4.0),
    ]
}

fn tr(host: &dyn ClientHost, key: &str, fallback: &str) -> String {
    host.text_string(&Text::translate_with_fallback(key, fallback, Vec::new()))
        .unwrap_or_else(|_| fallback.to_string())
}

fn tr_arg(host: &dyn ClientHost, key: &str, fallback_template: &str, arg: &str) -> String {
    host.text_string(&Text::translate_with_fallback(
        key,
        fallback_template,
        vec![Text::literal(arg)],
    ))
    .unwrap_or_else(|_| fallback_template.replacen("%s", arg, 1))
}

fn fit_text(draw: &dyn DrawContext, text: &str, max_width: f32) -> String {
    if max_width <= 0.0 {
        return String::new();
    }
    if draw.text_width(text) <= max_width {
        return text.to_string();
    }
    let ellipsis = "...";
    let ellipsis_w = draw.text_width(ellipsis);
    if ellipsis_w >= max_width {
        return String::new();
    }
    let budget = max_width - ellipsis_w;
    let mut out = String::new();
    for ch in text.chars() {
        let prev_len = out.len();
        out.push(ch);
        if draw.text_width(&out) > budget {
            out.truncate(prev_len);
            break;
        }
    }
    out.push_str(ellipsis);
    out
}

/// Keep the end of the rename input buffer visible so the cursor stays in view.
fn fit_rename_prompt(
    draw: &dyn DrawContext,
    prefix: &str,
    buf: &str,
    suffix: &str,
    max_width: f32,
) -> String {
    let full = format!("{prefix}{buf}{suffix}");
    if draw.text_width(&full) <= max_width {
        return full;
    }
    let chars: Vec<char> = buf.chars().collect();
    for start in 0..=chars.len() {
        let tail: String = chars[start..].iter().collect();
        let candidate = format!("{prefix}...{tail}{suffix}");
        if draw.text_width(&candidate) <= max_width {
            return candidate;
        }
    }
    fit_text(draw, &format!("{prefix}{suffix}"), max_width)
}

pub fn render(host: &dyn ClientHost, draw: &mut dyn DrawContext, screen: &ScreenView<'_>) {
    if host.mod_screen() != Some(MOD_ID) {
        return;
    }
    let size = draw.size();
    let _ = session::with_client(|state| {
        state.draw_size = size;
        state.page = clamp_page(state.page, state.stones.len());
        state.selected = clamp_selected(state.selected, state.page, state.stones.len());
    });
    let ui = session::with_client(|state| state.clone()).unwrap_or_default();
    let origin = panel_origin(size);
    let panel_rect = [origin[0], origin[1], PANEL_W, PANEL_H];
    let clipped = draw.push_clip(panel_rect).is_ok();

    draw.fill(panel_rect, 0xE0101828);
    draw.fill([origin[0], origin[1], PANEL_W, 18.0], 0xF01C2A44);

    let title = tr(host, "runestones.screen.title", "Runestones");
    let xp_label = tr_arg(host, "runestones.screen.xp", "XP %s", &ui.xp.to_string());
    let xp_w = draw.text_width(&xp_label).min(CONTENT_W * 0.5);
    let xp_x = origin[0] + PANEL_W - PANEL_PAD_X - xp_w;
    let title_max_w = (xp_x - (origin[0] + PANEL_PAD_X) - 6.0).max(0.0);
    draw.text(
        &fit_text(draw, &title, title_max_w),
        [origin[0] + PANEL_PAD_X, origin[1] + 5.0],
        0xFFE8F0FF,
        true,
    );
    draw.text(
        &fit_text(draw, &xp_label, xp_w),
        [xp_x, origin[1] + 5.0],
        0xFFB8D0FF,
        true,
    );

    if ui.stones.is_empty() {
        let empty = tr(
            host,
            "runestones.screen.empty",
            "No discovered runestones yet.",
        );
        draw.text(
            &fit_text(draw, &empty, CONTENT_W),
            [origin[0] + PANEL_PAD_X, origin[1] + LIST_TOP],
            0xFFD0D8E8,
            true,
        );
    } else {
        let (start, end) = page_range(ui.page, ui.stones.len());
        for (row, stone) in ui.stones[start..end].iter().enumerate() {
            let index = start + row;
            let y = origin[1] + LIST_TOP + row as f32 * ROW_H;
            if index == ui.selected {
                draw.fill([origin[0] + 4.0, y - 1.0, PANEL_W - 8.0, ROW_H], 0x80305080);
            }
            let mark = if stone.global { "*" } else { " " };
            let suffix = format!("  {} XP  ({}, {}, {})", stone.cost, stone.x, stone.y, stone.z);
            let full_line = format!("{mark}{}{suffix}", stone.name);
            let line = if draw.text_width(&full_line) <= CONTENT_W {
                full_line
            } else {
                let prefix_w = draw.text_width(mark);
                let suffix_w = draw.text_width(&suffix);
                let name_budget = CONTENT_W - prefix_w - suffix_w;
                if name_budget > 20.0 {
                    let short_name = fit_text(draw, &stone.name, name_budget);
                    format!("{mark}{short_name}{suffix}")
                } else {
                    fit_text(draw, &full_line, CONTENT_W)
                }
            };
            draw.text(&line, [origin[0] + PANEL_PAD_X, y], 0xFFF4F7FF, true);
        }
        let prev_label = tr(host, "runestones.screen.prev", "Prev");
        let next_label = tr(host, "runestones.screen.next", "Next");
        draw_button(draw, origin, 8.0, PAGE_Y, &prev_label);
        let pages = page_count(ui.stones.len());
        let page_text = format!("{} / {}", ui.page + 1, pages);
        let page_w = draw.text_width(&page_text);
        let page_x = origin[0] + (PANEL_W - page_w) * 0.5;
        draw.text(&page_text, [page_x, origin[1] + PAGE_Y + 3.0], 0xFFE8F0FF, true);
        draw_button(draw, origin, 176.0, PAGE_Y, &next_label);
        if let Some(stone) = ui.stones.get(ui.selected) {
            let cost_label = tr_arg(
                host,
                "runestones.screen.cost",
                "Cost: %s XP",
                &stone.cost.to_string(),
            );
            let info = format!("{cost_label}   {}", stone.dimension);
            draw.text(
                &fit_text(draw, &info, CONTENT_W),
                [origin[0] + PANEL_PAD_X, origin[1] + COST_Y],
                0xFFC8E0FF,
                true,
            );
        }
    }

    if ui.rename_mode {
        let prompt_tpl = tr(host, "runestones.screen.name_prompt", "Name: %s_");
        let (prefix, suffix) = prompt_tpl.split_once("%s").unwrap_or(("Name: ", "_"));
        let prompt = fit_rename_prompt(draw, prefix, &ui.rename_buf, suffix, RENAME_FIELD_W);
        draw.text(
            &prompt,
            [origin[0] + PANEL_PAD_X, origin[1] + BUTTON_Y + 3.0],
            0xFFFFF0C0,
            true,
        );
        let save_label = tr(host, "runestones.screen.save", "Save");
        draw_button(draw, origin, 176.0, BUTTON_Y, &save_label);
    } else {
        let travel_label = tr(host, "runestones.screen.travel", "Travel");
        let rename_label = tr(host, "runestones.screen.rename", "Rename");
        let close_label = tr(host, "runestones.screen.close", "Close");
        draw_button(draw, origin, 8.0, BUTTON_Y, &travel_label);
        draw_button(draw, origin, 64.0, BUTTON_Y, &rename_label);
        if ui.can_global {
            let global_label = tr(host, "runestones.screen.global", "Global");
            draw_button(draw, origin, 120.0, BUTTON_Y, &global_label);
        }
        draw_button(draw, origin, 176.0, BUTTON_Y, &close_label);
    }

    let notice = if !ui.notice.is_empty() {
        ui.notice.clone()
    } else if ui.rename_mode {
        tr(
            host,
            "runestones.msg.rename_prompt",
            "Type a new name, then Save.",
        )
    } else {
        String::new()
    };
    if !notice.is_empty() {
        draw.text(
            &fit_text(draw, &notice, CONTENT_W),
            [origin[0] + PANEL_PAD_X, origin[1] + NOTICE_Y],
            0xFFFFD080,
            true,
        );
    }

    if clipped {
        let _ = draw.pop_clip();
    }

    let _ = screen;
}

fn draw_button(draw: &mut dyn DrawContext, origin: [f32; 2], x: f32, y: f32, label: &str) {
    let rect = [origin[0] + x, origin[1] + y, BTN_W, BTN_H];
    draw.fill(rect, 0xFF2A4068);
    let fitted = fit_text(draw, label, BTN_W - 4.0);
    let text_w = draw.text_width(&fitted);
    let text_x = rect[0] + ((BTN_W - text_w) * 0.5).max(2.0);
    draw.text(&fitted, [text_x, rect[1] + 3.0], 0xFFFFFFFF, true);
}

fn hit(mouse: [f32; 2], rect: [f32; 4]) -> bool {
    mouse[0] >= rect[0]
        && mouse[0] <= rect[0] + rect[2]
        && mouse[1] >= rect[1]
        && mouse[1] <= rect[1] + rect[3]
}

pub fn click(host: &dyn ClientHost, screen: &ScreenView<'_>, button: i32) -> Flow {
    if host.mod_screen() != Some(MOD_ID) || button != 0 {
        return Flow::Continue;
    }
    let size = session::with_client(|ui| ui.draw_size)
        .filter(|size| size[0] > 0.0 && size[1] > 0.0)
        .unwrap_or([screen.rect[2], screen.rect[3]]);
    let origin = panel_origin(size);
    let mouse = screen.mouse;
    let in_panel = hit(mouse, [origin[0], origin[1], PANEL_W, PANEL_H]);
    let rename_mode = session::with_client(|ui| ui.rename_mode).unwrap_or(false);

    // Clicking outside the panel cleanly cancels rename mode (keeping the screen open),
    // or closes the screen when not renaming.
    if !in_panel {
        if rename_mode {
            let _ = session::with_client(|ui| {
                ui.rename_mode = false;
                ui.rename_buf.clear();
                ui.notice.clear();
            });
        } else {
            let _ = session::with_client(|ui| {
                ui.close_requested = true;
                ui.pending = Some(ServerMsg::Close);
            });
        }
        return Flow::Cancel;
    }

    if rename_mode {
        if hit(mouse, [origin[0] + 176.0, origin[1] + BUTTON_Y, BTN_W, BTN_H]) {
            let selected = session::with_client(|ui| ui.selected);
            confirm_rename(selected);
        }
        return Flow::Cancel;
    }

    let selected = session::with_client(|ui| {
        ui.page = clamp_page(ui.page, ui.stones.len());
        let (start, end) = page_range(ui.page, ui.stones.len());
        for row in 0..(end.saturating_sub(start)).min(PAGE_SIZE) {
            let y = origin[1] + LIST_TOP + row as f32 * ROW_H;
            if hit(mouse, [origin[0] + 4.0, y - 1.0, PANEL_W - 8.0, ROW_H]) {
                ui.selected = start + row;
                return Some(ui.selected);
            }
        }
        Some(ui.selected)
    })
    .flatten();

    if hit(mouse, [origin[0] + 8.0, origin[1] + PAGE_Y, BTN_W, BTN_H]) {
        let _ = session::with_client(|ui| {
            if ui.page > 0 {
                ui.page -= 1;
            }
            ui.page = clamp_page(ui.page, ui.stones.len());
            ui.selected = clamp_selected(ui.selected, ui.page, ui.stones.len());
        });
        return Flow::Cancel;
    }
    if hit(mouse, [origin[0] + 176.0, origin[1] + PAGE_Y, BTN_W, BTN_H]) {
        let _ = session::with_client(|ui| {
            ui.page = clamp_page(ui.page.saturating_add(1), ui.stones.len());
            ui.selected = clamp_selected(ui.selected, ui.page, ui.stones.len());
        });
        return Flow::Cancel;
    }

    if hit(mouse, [origin[0] + 8.0, origin[1] + BUTTON_Y, BTN_W, BTN_H]) {
        if let Some(id) = selected_id(selected) {
            queue(ServerMsg::Travel { id });
        }
        return Flow::Cancel;
    }
    if hit(mouse, [origin[0] + 64.0, origin[1] + BUTTON_Y, BTN_W, BTN_H]) {
        begin_rename(host, selected);
        return Flow::Cancel;
    }
    let can_global = session::with_client(|ui| ui.can_global).unwrap_or(false);
    if can_global && hit(mouse, [origin[0] + 120.0, origin[1] + BUTTON_Y, BTN_W, BTN_H]) {
        if let Some(id) = selected_id(selected) {
            queue(ServerMsg::ToggleGlobal { id });
        }
        return Flow::Cancel;
    }
    if hit(mouse, [origin[0] + 176.0, origin[1] + BUTTON_Y, BTN_W, BTN_H]) {
        let _ = session::with_client(|ui| {
            ui.close_requested = true;
            ui.pending = Some(ServerMsg::Close);
        });
        return Flow::Cancel;
    }
    Flow::Cancel
}

fn selected_id(selected: Option<usize>) -> Option<i64> {
    let index = selected?;
    session::with_client(|ui| ui.stones.get(index).map(|stone| stone.id)).flatten()
}

fn queue(msg: ServerMsg) {
    let _ = session::with_client(|ui| ui.pending = Some(msg));
}

fn begin_rename(host: &dyn ClientHost, selected: Option<usize>) {
    let Some(index) = selected else {
        return;
    };
    let prompt = tr(
        host,
        "runestones.msg.rename_prompt",
        "Type a new name, then Save.",
    );
    let forbidden = tr(
        host,
        "runestones.msg.forbidden",
        "You cannot change that runestone.",
    );
    let _ = session::with_client(|ui| {
        if let Some(stone) = ui.stones.get(index) {
            if stone.owned || ui.can_global {
                ui.rename_mode = true;
                ui.rename_buf = stone.name.clone();
                ui.notice = prompt;
            } else {
                ui.notice = forbidden;
            }
        }
    });
}

fn confirm_rename(selected: Option<usize>) {
    let Some(id) = selected_id(selected) else {
        return;
    };
    let name = session::with_client(|ui| ui.rename_buf.clone()).unwrap_or_default();
    if name.trim().is_empty() {
        let _ = session::with_client(|ui| {
            ui.rename_mode = false;
            ui.rename_buf.clear();
            ui.notice.clear();
        });
        return;
    }
    let _ = session::with_client(|ui| {
        ui.rename_mode = false;
        ui.rename_buf.clear();
        ui.pending = Some(ServerMsg::Rename { id, name });
    });
}

pub fn flush_client_actions(host: &mut dyn ClientHost) {
    let pending = session::with_client(|ui| ui.pending.take()).flatten();
    let Some(msg) = pending else {
        return;
    };
    let Some(to_server) = crate::payloads::to_server() else {
        return;
    };
    let closing = matches!(msg, ServerMsg::Close);
    let _ = to_server.send(host, &msg);
    if closing {
        host.mod_screen_close(MOD_ID);
        let _ = session::with_client(|ui| {
            ui.close_requested = false;
            ui.stones.clear();
            ui.rename_mode = false;
            ui.rename_buf.clear();
            ui.page = 0;
        });
    }
}

pub fn key(host: &dyn ClientHost, key: &str) -> Flow {
    if host.mod_screen() != Some(MOD_ID) {
        return Flow::Continue;
    }
    if key == "key.keyboard.escape" {
        let rename_mode = session::with_client(|ui| ui.rename_mode).unwrap_or(false);
        if rename_mode {
            let _ = session::with_client(|ui| {
                ui.rename_mode = false;
                ui.rename_buf.clear();
                ui.notice.clear();
            });
            return Flow::Cancel;
        }
        let _ = session::with_client(|ui| {
            ui.close_requested = true;
            ui.pending = Some(ServerMsg::Close);
        });
        return Flow::Cancel;
    }
    let rename_mode = session::with_client(|ui| ui.rename_mode).unwrap_or(false);
    if !rename_mode {
        if key == "key.keyboard.left" || key == "key.keyboard.page.up" {
            let _ = session::with_client(|ui| {
                if ui.page > 0 {
                    ui.page -= 1;
                }
                ui.page = clamp_page(ui.page, ui.stones.len());
                ui.selected = clamp_selected(ui.selected, ui.page, ui.stones.len());
            });
            return Flow::Cancel;
        }
        if key == "key.keyboard.right" || key == "key.keyboard.page.down" {
            let _ = session::with_client(|ui| {
                ui.page = clamp_page(ui.page.saturating_add(1), ui.stones.len());
                ui.selected = clamp_selected(ui.selected, ui.page, ui.stones.len());
            });
            return Flow::Cancel;
        }
        return Flow::Continue;
    }
    if key == "key.keyboard.backspace" {
        let _ = session::with_client(|ui| {
            ui.rename_buf.pop();
        });
        return Flow::Cancel;
    }
    if key == "key.keyboard.enter" || key == "key.keyboard.kp.enter" {
        let selected = session::with_client(|ui| ui.selected).unwrap_or(0);
        confirm_rename(Some(selected));
        return Flow::Cancel;
    }
    Flow::Cancel
}

pub fn typed(host: &dyn ClientHost, ch: char) -> Flow {
    if host.mod_screen() != Some(MOD_ID) {
        return Flow::Continue;
    }
    let rename_mode = session::with_client(|ui| ui.rename_mode).unwrap_or(false);
    if !rename_mode {
        return Flow::Continue;
    }
    if !ch.is_control() {
        let _ = session::with_client(|ui| {
            if ui.rename_buf.chars().count() < MAX_NAME_LEN {
                ui.rename_buf.push(ch);
            }
        });
    }
    Flow::Cancel
}
