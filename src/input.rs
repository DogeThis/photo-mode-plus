use engage::pad::Pad;

pub const STICK_DEADZONE: f32 = 0.15;

/// Saved pad pointer — set at the start of each tick hook so analog stick
/// helpers can read input without needing the pad reference threaded through.
static mut CURRENT_PAD: *const Pad = std::ptr::null();

/// Save the current pad reference for use by analog stick helpers.
pub fn set_current_pad(pad: &Pad) {
    unsafe { CURRENT_PAD = pad as *const Pad; }
}

pub fn get_left_stick(pad: &Pad) -> (f32, f32) {
    unsafe {
        let npad_ptr = &pad.npad_state as *const _ as *const u8;
        let lx_raw = *(npad_ptr.add(0x10) as *const i32);
        let ly_raw = *(npad_ptr.add(0x14) as *const i32);

        let lx = lx_raw as f32 / 32767.0;
        let ly = ly_raw as f32 / 32767.0;

        (apply_deadzone(lx), apply_deadzone(ly))
    }
}

pub fn get_right_stick(pad: &Pad) -> (f32, f32) {
    unsafe {
        let npad_ptr = &pad.npad_state as *const _ as *const u8;
        let rx_raw = *(npad_ptr.add(0x18) as *const i32);
        let ry_raw = *(npad_ptr.add(0x1C) as *const i32);

        let rx = rx_raw as f32 / 32767.0;
        let ry = ry_raw as f32 / 32767.0;

        (apply_deadzone(rx), apply_deadzone(ry))
    }
}

pub fn apply_deadzone(value: f32) -> f32 {
    if value.abs() < STICK_DEADZONE {
        0.0
    } else {
        let sign = if value > 0.0 { 1.0 } else { -1.0 };
        sign * (value.abs() - STICK_DEADZONE) / (1.0 - STICK_DEADZONE)
    }
}

/// Frame cooldown for d-pad hold repeat.
static mut DPAD_HOLD_COOLDOWN: u32 = 0;

/// D-pad initial hold delay before repeat starts (frames).
const DPAD_INITIAL_DELAY: u32 = 20;
/// D-pad repeat rate once hold repeat is active (frames between steps).
const DPAD_REPEAT_RATE: u32 = 5;

/// Read d-pad left/right as a direction: -1, 0, or +1.
/// Supports both edge detection (first press) and hold-repeat with initial delay.
unsafe fn dpad_lr_direction() -> i32 {
    use crate::buttons::Button;
    if CURRENT_PAD.is_null() { return 0; }
    let pad = &*CURRENT_PAD;
    let npad_ptr = &pad.npad_state as *const _ as *const u8;
    let buttons = *(npad_ptr.add(0x08) as *const u64);
    let old_ptr = &pad.old_buttons as *const _ as *const u8;
    let old_buttons = *(old_ptr as *const u64);
    let left_bit = Button::DPAD_LEFT.bit();
    let right_bit = Button::DPAD_RIGHT.bit();
    let held_left = (buttons & left_bit) != 0;
    let held_right = (buttons & right_bit) != 0;
    let pressed_left = held_left && (old_buttons & left_bit) == 0;
    let pressed_right = held_right && (old_buttons & right_bit) == 0;

    // Edge detection: first press fires immediately
    if pressed_right || pressed_left {
        DPAD_HOLD_COOLDOWN = DPAD_INITIAL_DELAY;
        return if pressed_right { 1 } else { -1 };
    }

    // Hold repeat: count down, fire on zero, reset to repeat rate
    if held_left || held_right {
        if DPAD_HOLD_COOLDOWN == 0 {
            DPAD_HOLD_COOLDOWN = DPAD_REPEAT_RATE;
            return if held_right { 1 } else { -1 };
        }
        DPAD_HOLD_COOLDOWN -= 1;
        return 0;
    }

    // Nothing held — reset cooldown
    DPAD_HOLD_COOLDOWN = 0;
    0
}

/// Public wrapper for dpad_lr_direction (for use from other modules).
pub fn dpad_lr_direction_pub() -> i32 {
    unsafe { dpad_lr_direction() }
}

/// Proportional analog stick + discrete d-pad value stepping.
///
/// - D-pad: edge-detected single step of `dpad_step` per press (with hold-repeat).
/// - Analog stick: continuous proportional change each frame.
///   Value changes by `sign(stick) * stick² * stick_speed` — quadratic curve gives
///   fine control at low deflection, full speed at full tilt.
pub fn step_value_proportional(current: f32, min: f32, max: f32, dpad_step: f32, stick_speed: f32) -> f32 {
    unsafe {
        if CURRENT_PAD.is_null() { return current; }

        // D-pad: edge-detected, one step per press
        let dpad = dpad_lr_direction();
        if dpad > 0 { return (current + dpad_step).min(max); }
        if dpad < 0 { return (current - dpad_step).max(min); }

        // Analog stick: proportional, no cooldown
        let (lx, _) = get_left_stick(&*CURRENT_PAD);
        if lx.abs() > 0.0 {
            let dt = crate::bindings::time_get_delta(None);
            let proportional = lx.signum() * lx * lx * stick_speed * dt * 30.0;
            (current + proportional).clamp(min, max)
        } else {
            current
        }
    }
}

/// Frame cooldown for menu position shifting (shared between somniel and kizuna — mutually exclusive).
static mut MENU_SHIFT_COOLDOWN: u32 = 0;

/// Compute whether the menu offset should shift left/right.
/// Takes raw button state, old button state, and stick X value (caller reads these from their source).
/// Updates crate::MENU_OFFSET_INDEX. Returns Some(new_x_offset) if changed.
pub unsafe fn compute_menu_offset_shift(
    buttons: u64, old_buttons: u64, stick_x: f32,
) -> Option<f32> {
    use crate::buttons::Button;
    const DPAD_LEFT: u64 = Button::DPAD_LEFT.bit();
    const DPAD_RIGHT: u64 = Button::DPAD_RIGHT.bit();

    let pressed_left = (buttons & DPAD_LEFT) != 0 && (old_buttons & DPAD_LEFT) == 0;
    let pressed_right = (buttons & DPAD_RIGHT) != 0 && (old_buttons & DPAD_RIGHT) == 0;

    let stick_shift = if stick_x.abs() > 0.5 {
        if MENU_SHIFT_COOLDOWN == 0 {
            MENU_SHIFT_COOLDOWN = 15;
            Some(stick_x > 0.0)
        } else {
            MENU_SHIFT_COOLDOWN -= 1;
            None
        }
    } else {
        MENU_SHIFT_COOLDOWN = 0;
        None
    };

    let go_left = pressed_left || matches!(stick_shift, Some(false));
    let go_right = pressed_right || matches!(stick_shift, Some(true));

    if !go_left && !go_right { return None; }

    let idx = &mut crate::MENU_OFFSET_INDEX;
    if go_left && *idx > 0 {
        *idx -= 1;
    } else if go_right && *idx < crate::MENU_OFFSETS.len() - 1 {
        *idx += 1;
    } else {
        return None;
    }

    Some(crate::MENU_OFFSETS[*idx])
}

/// Fractional index accumulator for table-based proportional sweep.
static mut TABLE_FRAC_INDEX: f32 = 0.0;

/// Table-based stepping with proportional analog sweep.
///
/// - D-pad: edge-detected, one table entry per press.
/// - Analog stick: sweeps through table entries proportionally.
///   Accumulates fractional index offset each frame; advances entry
///   when crossing an integer boundary.
pub fn step_value_table_proportional(current: f32, steps: &[f32], sweep_speed: f32) -> f32 {
    unsafe {
        if CURRENT_PAD.is_null() || steps.is_empty() { return current; }

        let find_closest = || -> usize {
            let mut best_idx = 0usize;
            let mut best_dist = f32::MAX;
            for (i, &v) in steps.iter().enumerate() {
                let d = (v - current).abs();
                if d < best_dist {
                    best_dist = d;
                    best_idx = i;
                }
            }
            best_idx
        };

        // D-pad: edge-detected, one step per press
        let dpad = dpad_lr_direction();
        if dpad != 0 {
            TABLE_FRAC_INDEX = 0.0;
            let idx = find_closest();
            return if dpad > 0 {
                steps[(idx + 1).min(steps.len() - 1)]
            } else {
                steps[idx.saturating_sub(1)]
            };
        }

        // Analog stick: accumulate fractional index (linear curve — discrete entries
        // don't need quadratic fine control, and it made partial deflection too slow)
        let (lx, _) = get_left_stick(&*CURRENT_PAD);
        if lx.abs() > 0.0 {
            let dt = crate::bindings::time_get_delta(None);
            TABLE_FRAC_INDEX += lx * sweep_speed * dt * 30.0;
            if TABLE_FRAC_INDEX.abs() >= 1.0 {
                let step_count = TABLE_FRAC_INDEX as i32;
                TABLE_FRAC_INDEX -= step_count as f32;
                let idx = find_closest();
                let new_idx = (idx as i32 + step_count)
                    .max(0)
                    .min(steps.len() as i32 - 1) as usize;
                steps[new_idx]
            } else {
                current
            }
        } else {
            TABLE_FRAC_INDEX = 0.0;
            current
        }
    }
}