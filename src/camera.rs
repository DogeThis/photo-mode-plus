//! Free camera control functions
//! Handles applying camera position/rotation/FOV to the game

use engage::pad::Pad;
use crate::state::{SESSION, is_free_cam_active};
use crate::types::Vector3;
use crate::bindings::{camera_get_main, camera_get_fov, camera_set_fov, component_get_transform, transform_get_position, transform_get_euler, transform_set_position, transform_set_euler, time_get_delta, get_camera_invert_settings};
use crate::input::{get_left_stick, get_right_stick};
use crate::math::{euler_to_forward, euler_to_right, clamp, normalize_angle};

// ============================================
// Light Control (L3 toggle in FreeCam)
/// Apply the current SESSION.cam to the game camera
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

        transform_set_position(transform, SESSION.cam.position, None);
        transform_set_euler(transform, SESSION.cam.euler, None);
        camera_set_fov(camera, SESSION.cam.fov, None);
    }
}

/// Initialize free camera by reading current game camera state
pub fn init_free_cam() {
    unsafe {
        // Only read from camera on first init - preserve our position on re-enable
        if !SESSION.cam_initialized {
            let camera = camera_get_main(None);
            if !camera.is_null() {
                let transform = component_get_transform(camera, None);
                if !transform.is_null() {
                    SESSION.cam.position = transform_get_position(transform, None);

                    // Read euler angles and normalize all to [-180, 180] range
                    let euler = transform_get_euler(transform, None);
                    SESSION.cam.euler = Vector3 {
                        x: normalize_angle(euler.x),
                        y: normalize_angle(euler.y),
                        z: 0.0,
                    };

                    SESSION.cam.fov = camera_get_fov(camera, None);
                    println!("[FreeCam] Inherited camera: pos=({:.1},{:.1},{:.1}) pitch={:.1} yaw={:.1} fov={:.1}",
                        SESSION.cam.position.x, SESSION.cam.position.y, SESSION.cam.position.z,
                        SESSION.cam.euler.x, SESSION.cam.euler.y, SESSION.cam.fov);
                } else {
                    println!("[FreeCam] Warning: transform is null, using default camera state");
                }
            } else {
                println!("[FreeCam] Warning: camera is null, using default camera state");
            }

            // Always save as original for R3 reset (even if we couldn't read from camera)
            SESSION.cam_original = Some(SESSION.cam);

            SESSION.cam_initialized = true;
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
        // Skip input processing if not in FreeCam state AND not in kizuna free cam
        if !is_free_cam_active() {
            apply_free_cam();
            return;
        }
        let dt = time_get_delta(None);
        let buttons = &pad.npad_state.buttons;

        let boost = if SESSION.fast_mode { 3.0 } else { 1.0 };
        const LOOK_SPEED: f32 = 60.0;
        let move_speed = SESSION.cam_move_speed * SESSION.sensitivity * boost;
        let look_speed = LOOK_SPEED;

        let forward = euler_to_forward(&SESSION.cam.euler);
        let right = euler_to_right(&SESSION.cam.euler);

        // Movement (left stick)
        {
            let (lx, ly) = get_left_stick(pad);

            // Forward/back (left stick Y)
            SESSION.cam.position.x += forward.x * ly * move_speed * dt;
            SESSION.cam.position.y += forward.y * ly * move_speed * dt;
            SESSION.cam.position.z += forward.z * ly * move_speed * dt;

            // Strafe (left stick X)
            SESSION.cam.position.x += right.x * lx * move_speed * dt;
            SESSION.cam.position.z += right.z * lx * move_speed * dt;
        }

        // D-pad movement (4-way: up/down/left/right)
        if buttons.up() {
            SESSION.cam.position.y += move_speed * dt;
        }
        if buttons.down() {
            SESSION.cam.position.y -= move_speed * dt;
        }
        // D-Pad strafe (left/right)
        if buttons.left() {
            // Strafe left (negative right vector)
            SESSION.cam.position.x -= right.x * move_speed * dt;
            SESSION.cam.position.z -= right.z * move_speed * dt;
        }
        if buttons.right() {
            // Strafe right (positive right vector)
            SESSION.cam.position.x += right.x * move_speed * dt;
            SESSION.cam.position.z += right.z * move_speed * dt;
        }

        // Dutch roll (tilt camera on roll axis) - L/R shoulder buttons
        // Skip during capture countdown to keep camera stable
        if SESSION.capture_countdown == 0 {
            let roll_speed = 45.0; // degrees per second
            if buttons.l() {
                SESSION.cam.euler.z += roll_speed * dt;
            }
            if buttons.r() {
                SESSION.cam.euler.z -= roll_speed * dt;
            }
            // Wrap roll to [-180, 180] for full rotation
            SESSION.cam.euler.z = normalize_angle(SESSION.cam.euler.z);
        }

        // Look (right stick) - scale sensitivity by FOV for smooth zoomed-in control
        let (rx, ry) = get_right_stick(pad);
        let fov_scale = SESSION.cam.fov / 60.0;  // 60° as baseline
        let adjusted_look_speed = look_speed * fov_scale;

        // Get camera invert settings from game config
        let (invert_horizontal, invert_vertical) = get_camera_invert_settings();

        // Yaw (horizontal look) with invert setting
        let yaw_dir = if invert_horizontal { -1.0 } else { 1.0 };
        SESSION.cam.euler.y += rx * adjusted_look_speed * dt * yaw_dir;

        // Pitch (vertical look) with invert setting
        let pitch_dir = if invert_vertical { 1.0 } else { -1.0 };
        SESSION.cam.euler.x += ry * adjusted_look_speed * dt * pitch_dir;
        SESSION.cam.euler.x = clamp(SESSION.cam.euler.x, -89.0, 89.0);

        SESSION.cam.euler.y = normalize_angle(SESSION.cam.euler.y);

        // FOV adjustment (ZL/ZR triggers)
        if buttons.zl() {
            SESSION.cam.fov = clamp(SESSION.cam.fov + 30.0 * dt, 5.0, 150.0);
        }
        if buttons.zr() {
            SESSION.cam.fov = clamp(SESSION.cam.fov - 30.0 * dt, 5.0, 150.0);
        }

        // R3 handled in main Update hook to open Camera Control menu

        apply_free_cam();
    }
}

