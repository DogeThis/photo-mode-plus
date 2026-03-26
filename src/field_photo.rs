//! Field Photo Mode — trigger native kizuna walk-around from the world map.
//!
//! R shoulder: open combined menu — "(Current)" at top, then off-map chapters.
//!
//! Uses the game's two-step jump pattern:
//! 1. SetJumpSeq(7) — write Kizuna label to MainSequence's static s_JumpLabel
//! 2. ProcInst.Jump(GmapSequence, Label.End=12) — tell GmapSequence to exit
//! When GmapSequence finishes cleanup, MainSequence reads s_JumpLabel and jumps to kizuna.

use engage::menu::{BasicMenu, BasicMenuItem, BasicMenuItemMethods, BasicMenuMethods, BasicMenuResult};
use engage::mess::Mess;
use engage::pad::Pad;
use engage::proc::{Bindable, ProcInst};
use engage::util::get_instance;
use unity::prelude::*;
use unity::system::List;

use crate::bindings::{
    GmapSequence, GameUserData, ChapterData, STATUS_ENCOUNT_MAP,
    gmap_spot_get_chapter,
    basic_menu_content_create,
    main_sequence_set_jump_seq, hub_variable_set_current_start_name,
    procinst_jump, game_user_data_set_chapter,
    titlebar_get_instance, titlebar_open_header, titlebar_close_header,
};

/// Whether we triggered a kizuna transition and need to restore flags on return
static mut KIZUNA_TRIGGERED: bool = false;

/// GameUserData.m_Sequence values
const SEQ_KIZUNA: i32 = 5;

/// GmapSequence.Label.End — the exit label for GmapSequence's proc descriptors
const GMAP_LABEL_END: i32 = 12;

// ============================================
// Off-Map Chapter Explorer (flat list)
// ============================================

/// Cached chapter pointers — only chapters NOT on the world map. Built once.
static mut OFFMAP_CHAPTERS: Vec<*const ChapterData> = Vec::new();

/// Whether the explorer menu is currently open
static mut EXPLORER_MENU_OPEN: bool = false;

/// Reference to the active explorer menu
static mut EXPLORER_MENU: Option<&'static BasicMenu<BasicMenuItem>> = None;

/// Returns true if a chapter CID should be excluded from the explorer.
/// Relay (CID_N), Challenge (CID_C), Versus (CID_V), and Prologue (CID_M000) are excluded.
fn is_excluded_chapter(cid: &str) -> bool {
    cid.starts_with("CID_N")
        || cid.starts_with("CID_C")
        || cid.starts_with("CID_V")
        || cid == "CID_M000"
}

/// Chapters that share a gmap spot with another chapter and become inaccessible
/// after the spot advances. Force-include these in the off-map explorer.
fn is_force_included(cid: &str) -> bool {
    cid == "CID_M021" // Ch21 shares M021M022 spot with Ch22; only Ch22 reachable after clear
}

/// Build the cached off-map chapter list. Iterates ChapterData.GetList() once,
/// keeps only chapters with a non-empty Field but no GmapSpot (not on the world map).
unsafe fn build_offmap_chapters() -> bool {
    if !OFFMAP_CHAPTERS.is_empty() {
        return true;
    }

    let list = match ChapterData::get_list() {
        Some(l) => l,
        None => {
            println!("[PhotoMode+] Failed to get ChapterData list");
            return false;
        }
    };

    let base = list.as_ptr() as *const *const ChapterData;
    let count = list.len();
    for i in 0..count {
        let chapter_ptr = *base.add(i);
        if chapter_ptr.is_null() { continue; }
        let chapter = &*chapter_ptr;

        // Must have a non-empty Field (the scene to load)
        let field = match chapter.get_field() {
            Some(s) if !s.to_string().is_empty() => s,
            _ => continue,
        };
        let _ = field;

        // Check CID for exclusions
        let cid_str = chapter.cid
            .map(|s| s.to_string())
            .unwrap_or_default();
        if is_excluded_chapter(&cid_str) { continue; }

        // Only include chapters WITHOUT a gmap spot (off-map),
        // plus force-included chapters that share a spot and become unreachable.
        if !is_force_included(&cid_str) {
            let has_gmap_spot = chapter.get_gmap_spot()
                .map(|s| !s.to_string().is_empty())
                .unwrap_or(false);
            if has_gmap_spot { continue; }
        }

        OFFMAP_CHAPTERS.push(chapter_ptr);
    }

    println!("[PhotoMode+] Off-map chapters: {} entries", OFFMAP_CHAPTERS.len());
    true
}

// ============================================
// Explorer Menu Item
// ============================================

struct ChapterExplorerItem;

impl BasicMenuItemMethods for ChapterExplorerItem {
    extern "C" fn get_name(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> &'static Il2CppString {
        unsafe {
            let idx = this.index as usize;
            // Item 0 = "(Current)" for the current gmap spot
            if idx == 0 {
                return Mess::get("MID_PFC_THIS_LOCATION");
            }
            // Items 1..N = off-map chapters
            let ch_idx = idx - 1;
            if ch_idx < OFFMAP_CHAPTERS.len() {
                let chapter = &*OFFMAP_CHAPTERS[ch_idx];
                // Resolve localized name via Mess::get(MSID)
                if let Some(name_msid) = chapter.name {
                    let msid_str = name_msid.to_string();
                    if !msid_str.is_empty() {
                        let localized = Mess::get(name_msid);
                        let loc_str = localized.to_string();
                        if !loc_str.is_empty() {
                            return localized;
                        }
                    }
                }
                // Fall back to CID
                if let Some(cid) = chapter.cid {
                    return cid;
                }
            }
            "???".into()
        }
    }

    extern "C" fn a_call(this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
        unsafe {
            let idx = this.index as usize;

            EXPLORER_MENU_OPEN = false;
            EXPLORER_MENU = None;
            close_explorer_titlebar();

            if idx == 0 {
                // "(Current)" — enter kizuna for current gmap spot
                println!("[PhotoMode+] Explorer selected: (Current)");
                if let Some(gmap) = GmapSequence::get_instance() {
                    trigger_kizuna(gmap);
                }
            } else {
                // Off-map chapter
                let ch_idx = idx - 1;
                if ch_idx < OFFMAP_CHAPTERS.len() {
                    let chapter_ptr = OFFMAP_CHAPTERS[ch_idx];
                    let chapter = &*chapter_ptr;
                    let cid_str = chapter.cid
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    println!("[PhotoMode+] Explorer selected: {} (index={})", cid_str, idx);

                    if let Some(gmap) = GmapSequence::get_instance() {
                        trigger_kizuna_with_chapter(gmap, chapter_ptr);
                    }
                }
            }
            BasicMenuResult::new().with_close_this(true)
        }
    }
}

extern "C" fn explorer_b_call(_this: &mut BasicMenuItem, _method_info: OptionalMethod) -> BasicMenuResult {
    unsafe {
        println!("[PhotoMode+] Explorer closed");
        EXPLORER_MENU_OPEN = false;
        EXPLORER_MENU = None;
        close_explorer_titlebar();
    }
    BasicMenuResult::new().with_close_this(true)
}

fn patch_explorer_vtable(item: &mut BasicMenuItem) {
    item.get_class_mut()
        .get_virtual_method_mut("ACall")
        .map(|method| method.method_ptr = ChapterExplorerItem::a_call as *mut u8);
    item.get_class_mut()
        .get_virtual_method_mut("BCall")
        .map(|method| method.method_ptr = explorer_b_call as *mut u8);
}

unsafe fn update_explorer_titlebar() {
    let title = Mess::get("MID_PFC_TITLE_EXPLORATION");
    let help = Mess::get("MID_PFC_HELP_EXPLORATION");

    let titlebar = titlebar_get_instance(None);
    if !titlebar.is_null() {
        titlebar_close_header(titlebar, None);
        titlebar_open_header(titlebar, title, help, std::ptr::null(), None);
    }
}

unsafe fn close_explorer_titlebar() {
    let titlebar = titlebar_get_instance(None);
    if !titlebar.is_null() {
        titlebar_close_header(titlebar, None);
    }
}

unsafe fn open_explorer_menu(gmap: &GmapSequence) -> bool {
    if EXPLORER_MENU_OPEN {
        return true;
    }

    if !build_offmap_chapters() {
        println!("[PhotoMode+] Failed to build off-map chapter list");
        return false;
    }

    let chapter_count = OFFMAP_CHAPTERS.len();
    let count = chapter_count + 1; // +1 for "(Current)"

    let menu_content = match basic_menu_content_create(None) {
        Some(mc) => mc,
        None => {
            println!("[PhotoMode+] Failed to create menu content");
            return false;
        }
    };

    let list = match List::<BasicMenuItem>::with_capacity(count as i32).ok() {
        Some(l) => l,
        None => {
            println!("[PhotoMode+] Failed to create item list");
            return false;
        }
    };

    for _ in 0..count {
        let item = BasicMenuItem::new_impl::<ChapterExplorerItem>();
        patch_explorer_vtable(item);
        list.add(item);
    }

    let menu = BasicMenu::new(list, menu_content);
    menu.set_show_row_num(count.min(8) as i32);
    let descs = menu.create_default_desc();
    let parent = gmap as *const GmapSequence as *const ProcInst;
    menu.create_bind(&*parent, descs, "ChapterExplorerMenu");
    menu.bind_parent_menu();

    EXPLORER_MENU = Some(menu);
    EXPLORER_MENU_OPEN = true;

    update_explorer_titlebar();

    println!("[PhotoMode+] Explorer opened: 1 current + {} off-map chapters", chapter_count);
    true
}

// ============================================
// Main Tick
// ============================================

/// Main tick for field photo mode — called from GmapSequence.Tick hook.
/// Returns true if we consumed the tick (block original).
pub fn field_photo_tick(gmap_this: &GmapSequence) -> bool {
    unsafe {
        // If explorer menu is open, block original tick
        if EXPLORER_MENU_OPEN {
            return true;
        }

        if KIZUNA_TRIGGERED {
            let gud = match GameUserData::get_instance() {
                Some(g) => g,
                None => {
                    KIZUNA_TRIGGERED = false;
                    return false;
                }
            };

            let seq = gud.get_sequence();

            if seq == SEQ_KIZUNA {
                return false;
            }

            // m_Sequence is no longer Kizuna — we're back on the world map
            gud.clear_status_flag(STATUS_ENCOUNT_MAP);
            KIZUNA_TRIGGERED = false;
            return false;
        }

        let pad = get_instance::<Pad>();

        // R shoulder press → combined menu (current + off-map chapters)
        let pressed_r = pad.npad_state.buttons.r()
            && !pad.old_buttons.r();
        if pressed_r {
            return open_explorer_menu(gmap_this);
        }

        false
    }
}

// ============================================
// Kizuna Transition
// ============================================

/// Trigger the kizuna walk-around for the current world map spot.
fn trigger_kizuna(gmap: &GmapSequence) -> bool {
    unsafe {
        let spot = gmap.get_now_spot();
        if spot.is_null() {
            return false;
        }

        let chapter = gmap_spot_get_chapter(spot, None);
        if chapter.is_null() {
            return false;
        }

        trigger_kizuna_with_chapter(gmap, chapter)
    }
}

/// Trigger the kizuna walk-around for a specific chapter.
fn trigger_kizuna_with_chapter(gmap: &GmapSequence, chapter: *const ChapterData) -> bool {
    unsafe {
        let field_str = match (*chapter).get_field() {
            Some(s) => s,
            None => return false,
        };
        let field_name = field_str.to_string();
        if field_name.is_empty() { return false; }

        let gud = match GameUserData::get_instance() {
            Some(g) => g,
            None => return false,
        };

        gud.set_status_flag(STATUS_ENCOUNT_MAP);
        game_user_data_set_chapter(
            gud as *const GameUserData as *const u8, chapter, None,
        );
        gud.set_sequence(SEQ_KIZUNA);

        let empty: &Il2CppString = "".into();
        hub_variable_set_current_start_name(empty, None);
        main_sequence_set_jump_seq(7, None);
        procinst_jump(gmap as *const GmapSequence as *const u8, GMAP_LABEL_END, None);

        KIZUNA_TRIGGERED = true;
        println!("[PhotoMode+] Field kizuna: '{}'", field_name);
        true
    }
}
