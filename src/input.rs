use engage::pad::Pad;

pub const STICK_DEADZONE: f32 = 0.15;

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