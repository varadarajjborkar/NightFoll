//! ui_move and ui_drag (spec 0.3.0): pointer moves, dwells and drags. The gesture plans live in
//! `crate::gesture` (pure, unit-tested); this file resolves refs and points and runs them.

use super::input::{self, Button};
use super::uia::resolve_point;
use crate::gesture;
use crate::result::{Out, ToolError, ToolResult};
use crate::tools::{arg_str, Args};

pub fn ui_move(a: &Args) -> ToolResult {
    let mods = gesture::args_modifiers(a).map_err(ToolError::failed)?;
    let hold = gesture::args_ms(a, "hold_ms", 0).map_err(ToolError::failed)?;
    let (x, y) = resolve_point(a, "ref", "x", "y", "ui_move")?
        .ok_or_else(|| ToolError::failed("ui_move needs a ref or both x and y"))?;
    let from = input::cursor_pos();
    input::run_gesture(&gesture::move_steps(from, (x, y), &mods, hold))?;
    Ok(Out::new(if hold > 0 {
        format!("Moved the pointer to {x},{y} and held {hold} ms.")
    } else {
        format!("Moved the pointer to {x},{y}.")
    })
    .with("x", x)
    .with("y", y)
    .with("hold_ms", hold))
}

pub fn ui_drag(a: &Args) -> ToolResult {
    let mods = gesture::args_modifiers(a).map_err(ToolError::failed)?;
    let hold = gesture::args_ms(a, "hold_ms", 0).map_err(ToolError::failed)?;
    let duration = gesture::args_ms(a, "duration_ms", 400).map_err(ToolError::failed)?;
    let button = Button::parse(arg_str(a, "button").unwrap_or("left"));
    let path = gesture::args_path(a).map_err(ToolError::failed)?;
    for (px, py) in &path {
        if !super::uia::point_in_screen(*px as f64, *py as f64) {
            return Err(ToolError::failed(format!("ui_drag: path point {px},{py} is outside every display")));
        }
    }
    let from = resolve_point(a, "from_ref", "from_x", "from_y", "ui_drag start")?;
    let to = resolve_point(a, "to_ref", "to_x", "to_y", "ui_drag end")?;
    let (Some(from), Some(to)) = (from, to) else {
        return Err(ToolError::failed(
            "ui_drag needs a start (from_ref or from_x and from_y) and an end (to_ref or to_x and to_y)",
        ));
    };
    input::run_gesture(&gesture::drag_steps(from, to, &path, button, &mods, duration, hold))?;
    Ok(Out::new(format!(
        "Dragged from {},{} to {},{} and released the button.",
        from.0, from.1, to.0, to.1
    ))
    .with("from_x", from.0)
    .with("from_y", from.1)
    .with("to_x", to.0)
    .with("to_y", to.1)
    .with("waypoints", path.len())
    .with("duration_ms", duration))
}
