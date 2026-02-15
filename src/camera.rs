//! Free camera control functions
//! Handles applying camera position/rotation/FOV to the game

use engage::pad::Pad;
use crate::state::{FREE_CAM_STATE, ORIGINAL_CAM_STATE, FREE_CAM_INITIALIZED, PHOTO_STATE, PHOTO_CAPTURE_COUNTDOWN};
use crate::state_machine::PhotoState;
use crate::types::Vector3;
use crate::bindings::{camera_get_main, camera_get_fov, camera_set_fov, component_get_transform, transform_get_position, transform_get_euler, transform_set_position, transform_set_euler, time_get_delta, get_camera_invert_settings};
use crate::input::{get_left_stick, get_right_stick};
use crate::math::{euler_to_forward, euler_to_right, clamp, normalize_angle};

/// Apply the current FREE_CAM_STATE to the game camera
pub fn apply_free_cam() {
    unsafe {
        let camera = camera_get_main(None);
        if camera.is_null() {
            return;
        }

        let transform = component_get_transform(camera, None);
        if transform.is_null() {
            return;
        }

        transform_set_position(transform, FREE_CAM_STATE.position, None);
        transform_set_euler(transform, FREE_CAM_STATE.euler, None);
        camera_set_fov(camera, FREE_CAM_STATE.fov, None);
    }
}

/// Initialize free camera by reading current game camera state
pub fn init_free_cam() {
    unsafe {
        // Only read from camera on first init - preserve our position on re-enable
        if !FREE_CAM_INITIALIZED {
            let camera = camera_get_main(None);
            if !camera.is_null() {
                let transform = component_get_transform(camera, None);
                if !transform.is_null() {
                    FREE_CAM_STATE.position = transform_get_position(transform, None);

                    // Read euler angles and normalize pitch to [-180, 180] range
                    let euler = transform_get_euler(transform, None);
                    FREE_CAM_STATE.euler = Vector3 {
                        x: normalize_angle(euler.x),
                        y: euler.y,
                        z: 0.0,
                    };

                    FREE_CAM_STATE.fov = camera_get_fov(camera, None);
                    println!("[FreeCam] Inherited camera: pos=({:.1},{:.1},{:.1}) pitch={:.1} yaw={:.1} fov={:.1}",
                        FREE_CAM_STATE.position.x, FREE_CAM_STATE.position.y, FREE_CAM_STATE.position.z,
                        FREE_CAM_STATE.euler.x, FREE_CAM_STATE.euler.y, FREE_CAM_STATE.fov);
                } else {
                    println!("[FreeCam] Warning: transform is null, using default camera state");
                }
            } else {
                println!("[FreeCam] Warning: camera is null, using default camera state");
            }

            // Always save as original for R3 reset (even if we couldn't read from camera)
            ORIGINAL_CAM_STATE = Some(FREE_CAM_STATE);

            FREE_CAM_INITIALIZED = true;
        }
        // Note: PHOTO_STATE is set to FreeCam by the caller (photograph_start_sequence_hook)
        println!("[PhotoMode+] FREE CAMERA ENABLED");
        println!("  Left Stick: Move forward/back/strafe");
        println!("  Right Stick: Look around");
        println!("  D-pad: Move in all 4 directions");
        println!("  L/R: Dutch roll (tilt)");
        println!("  ZL: Zoom out | ZR: Zoom in");
        println!("  Minus: Photo Command menu");
        println!("  R3: Camera Control menu (+ Take Photo)");
    }
}

/// Update free camera based on controller input
pub fn update_free_cam(pad: &Pad) {
    unsafe {
        // Skip input processing if not in FreeCam state (menu/keyboard/dialog/etc)
        if !matches!(PHOTO_STATE, PhotoState::FreeCam) {
            apply_free_cam();
            return;
        }
        let dt = time_get_delta(None);
        let buttons = &pad.npad_state.buttons;

        let move_speed = FREE_CAM_STATE.move_speed;
        let look_speed = FREE_CAM_STATE.look_speed;

        // Movement (left stick)
        let (lx, ly) = get_left_stick(pad);
        let forward = euler_to_forward(&FREE_CAM_STATE.euler);
        let right = euler_to_right(&FREE_CAM_STATE.euler);

        // Forward/back (left stick Y)
        FREE_CAM_STATE.position.x += forward.x * ly * move_speed * dt;
        FREE_CAM_STATE.position.y += forward.y * ly * move_speed * dt;
        FREE_CAM_STATE.position.z += forward.z * ly * move_speed * dt;

        // Strafe (left stick X)
        FREE_CAM_STATE.position.x += right.x * lx * move_speed * dt;
        FREE_CAM_STATE.position.z += right.z * lx * move_speed * dt;

        // D-pad movement (4-way: up/down/left/right)
        if buttons.up() {
            FREE_CAM_STATE.position.y += move_speed * dt;
        }
        if buttons.down() {
            FREE_CAM_STATE.position.y -= move_speed * dt;
        }
        // D-Pad strafe (left/right)
        if buttons.left() {
            // Strafe left (negative right vector)
            FREE_CAM_STATE.position.x -= right.x * move_speed * dt;
            FREE_CAM_STATE.position.z -= right.z * move_speed * dt;
        }
        if buttons.right() {
            // Strafe right (positive right vector)
            FREE_CAM_STATE.position.x += right.x * move_speed * dt;
            FREE_CAM_STATE.position.z += right.z * move_speed * dt;
        }

        // Dutch roll (tilt camera on roll axis) - L/R shoulder buttons
        // Skip during capture countdown to keep camera stable
        if PHOTO_CAPTURE_COUNTDOWN == 0 {
            let roll_speed = 45.0; // degrees per second
            if buttons.l() {
                FREE_CAM_STATE.euler.z += roll_speed * dt;
            }
            if buttons.r() {
                FREE_CAM_STATE.euler.z -= roll_speed * dt;
            }
            // Wrap roll to [-180, 180] for full rotation
            FREE_CAM_STATE.euler.z = normalize_angle(FREE_CAM_STATE.euler.z);
        }

        // Look (right stick) - scale sensitivity by FOV for smooth zoomed-in control
        let (rx, ry) = get_right_stick(pad);
        let fov_scale = FREE_CAM_STATE.fov / 60.0;  // 60° as baseline
        let adjusted_look_speed = look_speed * fov_scale;

        // Get camera invert settings from game config
        let (invert_horizontal, invert_vertical) = get_camera_invert_settings();

        // Yaw (horizontal look) with invert setting
        let yaw_dir = if invert_horizontal { -1.0 } else { 1.0 };
        FREE_CAM_STATE.euler.y += rx * adjusted_look_speed * dt * yaw_dir;

        // Pitch (vertical look) with invert setting
        let pitch_dir = if invert_vertical { 1.0 } else { -1.0 };
        FREE_CAM_STATE.euler.x += ry * adjusted_look_speed * dt * pitch_dir;
        FREE_CAM_STATE.euler.x = clamp(FREE_CAM_STATE.euler.x, -89.0, 89.0);

        // Wrap yaw to 0-360
        while FREE_CAM_STATE.euler.y < 0.0 {
            FREE_CAM_STATE.euler.y += 360.0;
        }
        while FREE_CAM_STATE.euler.y >= 360.0 {
            FREE_CAM_STATE.euler.y -= 360.0;
        }

        // FOV adjustment (ZL/ZR triggers)
        if buttons.zl() {
            FREE_CAM_STATE.fov = clamp(FREE_CAM_STATE.fov + 30.0 * dt, 5.0, 150.0);
        }
        if buttons.zr() {
            FREE_CAM_STATE.fov = clamp(FREE_CAM_STATE.fov - 30.0 * dt, 5.0, 150.0);
        }

        // R3 handled in main Update hook to open Camera Control menu

        apply_free_cam();
    }
}