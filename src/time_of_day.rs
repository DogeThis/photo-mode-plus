//! Time of Day change functions
//! Handles switching between Morning, Day, Evening, Night

use engage::hub::hubsequence::HubSequence;
use crate::state::SESSION;
use crate::bindings::{
    hub_variable_set_timezone, custom_rp_set_lut_mode, gameobject_find,
    gameobject_get_component, hub_variable_get_current_scene_name, hub_env_load,
    monobehaviour_start_coroutine, hub_env_apply, hub_env_sub_push_params, find_object_of_type,
    hub_sequence_play_bgm_hub, find_child_game_object, gameobject_set_active,
};

/// Get human-readable name for timezone
pub fn get_timezone_name(timezone: i32) -> &'static str {
    match timezone {
        0 => "Morning",
        1 => "Day",
        2 => "Evening",
        3 => "Night",
        _ => "Unknown",
    }
}

/// Helper to get System.Type from namespace/class name for FindObjectOfType
fn get_system_type_for_class(namespace: &str, name: &str) -> Option<*const u8> {
    use unity::il2cpp::class::Il2CppClass;

    let class = Il2CppClass::from_name(namespace, name).ok()?;
    let il2cpp_type = class.get_type();
    let reflection_type = unity::il2cpp::Il2CppType::get_object(il2cpp_type).ok()?;
    Some(reflection_type as *const _ as *const u8)
}

// ============================================
// Shared menu helpers (used by both Somniel and Kizuna TimeOfDay items)
// ============================================

use engage::menu::{BasicMenuItem, BasicMenuItemAttribute};
use engage::mess::Mess;
use unity::prelude::*;

/// Shared get_name for TimeOfDay menu items.
pub extern "C" fn tod_get_name(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> &'static Il2CppString {
    let mid = match this.index {
        0 => "MID_PFC_TOD_MORNING",
        1 => "MID_PFC_TOD_DAY",
        2 => "MID_PFC_TOD_EVENING",
        3 => "MID_PFC_TOD_NIGHT",
        _ => return "???".into(),
    };
    Mess::get(mid)
}

/// Shared build_attributes for TimeOfDay menu items.
pub extern "C" fn tod_build_attributes(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuItemAttribute {
    unsafe {
        let item_index = if this.index < 0 {
            *(&this.index as *const i32).offset(1)
        } else {
            this.index
        };
        if item_index == SESSION.timezone {
            BasicMenuItemAttribute::Disable
        } else {
            BasicMenuItemAttribute::Enable
        }
    }
}

/// Change the time of day (timezone) with full visual update
/// Handles: HubVariable, LUT, HubEnv.Load coroutine, HubEnvSub, Sound, Effect, BGM
pub fn change_time_of_day(new_timezone: i32) {
    unsafe {
        println!("[PhotoMode+] Changing time of day to {} ({})", new_timezone, get_timezone_name(new_timezone));

        // 1. Update the game's timezone variable (persists to save)
        hub_variable_set_timezone(new_timezone, None);
        SESSION.timezone = new_timezone;

        // 2. Update color grading LUT (immediate visual change)
        custom_rp_set_lut_mode(new_timezone, None);

        // 3. Find HubEnv and start the Load coroutine (loads lightmaps, skybox, etc.)
        let hub_env_go = gameobject_find("HubEnv".into(), None);
        if !hub_env_go.is_null() {
            if let Some(hub_env_type) = get_system_type_for_class("App", "HubEnv") {
                let hub_env = gameobject_get_component(hub_env_go, hub_env_type, None);
                if !hub_env.is_null() {
                    if let Some(scene_name) = hub_variable_get_current_scene_name(None) {
                        let load_coroutine = hub_env_load(hub_env, scene_name, new_timezone, None);
                        if !load_coroutine.is_null() {
                            monobehaviour_start_coroutine(hub_env, load_coroutine, None);
                            hub_env_apply(hub_env, new_timezone, None);
                            println!("[PhotoMode+] HubEnv Load+Apply started");
                        } else {
                            println!("[PhotoMode+] HubEnv.Load returned null coroutine");
                        }
                    } else {
                        println!("[PhotoMode+] No scene name, falling back to Apply only");
                        hub_env_apply(hub_env, new_timezone, None);
                    }
                } else {
                    println!("[PhotoMode+] Could not get HubEnv component");
                }
            }
        } else {
            println!("[PhotoMode+] HubEnv not found (may not be in Hub)");
        }

        // 4. Update HubEnvSub (sub-area lighting parameters)
        if let Some(hub_env_sub_type) = get_system_type_for_class("App", "HubEnvSub") {
            let hub_env_sub = find_object_of_type(hub_env_sub_type, true, None);
            if !hub_env_sub.is_null() {
                hub_env_sub_push_params(hub_env_sub, new_timezone, None);
                println!("[PhotoMode+] HubEnvSub.PushParams applied");
            } else {
                println!("[PhotoMode+] HubEnvSub not found");
            }
        }

        // 4b. Toggle Sound timezone children (ambient audio)
        let sound_go = gameobject_find("Sound".into(), None);
        if !sound_go.is_null() {
            let names = ["Morning", "Day", "Evening", "Night"];
            for (i, name) in names.iter().enumerate() {
                let child = find_child_game_object(sound_go, (*name).into(), None);
                if !child.is_null() {
                    gameobject_set_active(child, i as i32 == new_timezone, None);
                }
            }
            println!("[PhotoMode+] Sound toggled (active: {})", get_timezone_name(new_timezone));
        }

        // 4c. Toggle Effect timezone children (stars, clouds, mist, etc.)
        let effect_go = gameobject_find("Effect".into(), None);
        if !effect_go.is_null() {
            let names = ["Morning", "Day", "Evening", "Night"];
            for (i, name) in names.iter().enumerate() {
                let child = find_child_game_object(effect_go, (*name).into(), None);
                if !child.is_null() {
                    gameobject_set_active(child, i as i32 == new_timezone, None);
                }
            }
            println!("[PhotoMode+] Effect toggled (active: {})", get_timezone_name(new_timezone));
        }

        // 5. Update the BGM to match the new timezone
        if HubSequence::is_exist_instance() {
            let hub_seq = HubSequence::get_instance();
            hub_sequence_play_bgm_hub(hub_seq, 0, None);
            println!("[PhotoMode+] BGM updated");
        }

        // 6. Reset light override and re-read new timezone's sun angles as baseline
        crate::light_control::reset_light_state();
        crate::light_control::init_light_values();

        println!("[PhotoMode+] Time of day change complete: {}", get_timezone_name(new_timezone));
    }
}
