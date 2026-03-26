//! Kizuna Photo Mode — PhotographDisposManager integration for kizuna walk-around.
//!
//! v0.28.6: Restructured to use the game's SetUp after LoadResource completes.
//! This lets SetUp build the anime controller dictionary, create DisposInfos,
//! and instantiate effect GOs — avoiding the empty dict crash in SetUpPause.

use unity::prelude::*;
use unity::il2cpp::class::Il2CppClass;

use engage::unitpool::UnitPool;
use engage::force::ForceType;

use crate::bindings::*;
use crate::state::*;

// ============================================
// IL2CPP Object Allocation Helpers
// ============================================

/// Allocate an IL2CPP object from a class reference.
/// Returns a raw pointer to the allocated object (with Il2CppObject header).
unsafe fn alloc_object(class: &Il2CppClass) -> *const u8 {
    let obj: &'static mut u8 = unity::il2cpp::instantiate_class(class)
        .expect("[PhotoMode+] Failed to allocate IL2CPP object");
    obj as *mut u8 as *const u8
}

use crate::state::GcHandle;

// ============================================
// Module-level state for vanilla menu navigation
// ============================================

/// Whether a slot has been selected at least once in this kizuna session.
/// When true, + button reopens edit dispos directly instead of slot selector.
pub static mut KIZUNA_SLOT_SELECTED: bool = false;

/// What to do when the current vanilla menu child dies.
/// Mutually exclusive — only one pending action at a time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VanillaMenuPending {
    /// No pending action — return to FreeCam.
    None,
    /// Open edit dispos menu.
    EditDispos,
    /// Open slot selector.
    SlotSelector,
    /// Open submenu by label (3=Character, 4=BodyAcc, 5=FaceAcc, 6=Pose, etc.).
    Submenu(i32),
    /// A submenu just closed — reopen edit dispos.
    SubmenuClosed,
}

pub static mut VANILLA_MENU_PENDING: VanillaMenuPending = VanillaMenuPending::None;

/// Cached MethodInfo (Rust heap) for EditDisposMenu ReturnHandler.
/// The MethodInfo is NOT a GC-managed object, so it's safe to cache in a Rust static.
static mut EDIT_DISPOS_HANDLER_METHOD_INFO: *const u8 = std::ptr::null();

/// Cached MethodInfo (Rust heap) for SelectDisposMenu ReturnHandler.
static mut SELECT_DISPOS_HANDLER_METHOD_INFO: *const u8 = std::ptr::null();

/// Cached Il2CppClass for EditDisposMenu.ReturnHandler.
static mut EDIT_DISPOS_HANDLER_CLASS: *const u8 = std::ptr::null();

/// Cached Il2CppClass for SelectDisposMenu.ReturnHandler.
static mut SELECT_DISPOS_HANDLER_CLASS: *const u8 = std::ptr::null();

// ============================================
// ReturnHandler delegates for vanilla menus
// ============================================

/// Return handler callback for the edit dispos menu.
/// Called when user presses A on an item. Label identifies which submenu to open:
///   3=Character, 4=BodyAcc, 5=FaceAcc, 6=Pose, 7=ScarfColor, 8=Weapon
/// Stores label in KIZUNA_PENDING_SUBMENU for the persistent hook to consume.
extern "C" fn kizuna_return_handler_fn(_this: *const u8, label: i32, _method: *const u8) {
    println!("[PhotoMode+] EditDisposMenu return handler: label={}", label);
    unsafe {
        if label == 1 {
            // Cancel/back — always go back to slot selector (matches vanilla behavior)
            println!("[PhotoMode+]   Back to slot selector");
            VANILLA_MENU_PENDING = VanillaMenuPending::SlotSelector;
            return;
        }
        if label < 3 || label > 8 {
            println!("[PhotoMode+]   Ignoring label {} (not a submenu)", label);
            return;
        }
        VANILLA_MENU_PENDING = VanillaMenuPending::Submenu(label);
        // DecisionDispos commits the current selection (like the real handler)
        if !KIZUNA.dispos_manager.is_null() {
            dispos_manager_decision_dispos(KIZUNA.dispos_manager, None);
        }
    }
}

/// Create a fresh ReturnHandler delegate for EditDisposMenu.
/// The delegate is GC-managed and MUST be stored in a managed object field (e.g. m_ReturnHandler)
/// immediately — we do NOT cache it in Rust statics because the GC can't scan those.
/// The MethodInfo is cached on the Rust heap (not GC-managed).
unsafe fn get_kizuna_return_handler() -> *const u8 {
    // Lazily resolve class and create MethodInfo (once)
    if EDIT_DISPOS_HANDLER_CLASS.is_null() {
        let handler_class = Il2CppClass::from_name("App", "PhotographEditDisposMenu/ReturnHandler")
            .or_else(|_| Il2CppClass::from_name("App", "PhotographEditDisposMenu.ReturnHandler"));

        if let Ok(class) = handler_class {
            EDIT_DISPOS_HANDLER_CLASS = class as *const _ as *const u8;

            let layout = std::alloc::Layout::from_size_align(0x60, 8).unwrap();
            let fake_mi = std::alloc::alloc_zeroed(layout);
            *(fake_mi.add(0x00) as *mut usize) = kizuna_return_handler_fn as usize;
            *(fake_mi.add(0x18) as *mut usize) = class as *const _ as usize; // klass
            // slot=0, parameters_count=0 — both left as zero from alloc_zeroed
            EDIT_DISPOS_HANDLER_METHOD_INFO = fake_mi as *const u8;
            println!("[PhotoMode+] Created EditDispos ReturnHandler MethodInfo");
        } else {
            println!("[PhotoMode+] WARNING: Could not find ReturnHandler class");
            return std::ptr::null();
        }
    }

    // Create a FRESH delegate each time — GC will keep it alive via m_ReturnHandler field
    // Use the game's .ctor which sets method_ptr, m_target (with GC barrier), and method.
    let class = &*(EDIT_DISPOS_HANDLER_CLASS as *const Il2CppClass);
    let obj = alloc_object(class);
    edit_dispos_return_handler_ctor(obj, obj, EDIT_DISPOS_HANDLER_METHOD_INFO, None);
    obj
}

/// Return handler callback for the slot selector menu.
/// ACall invokes handler(2) = slot confirmed → open edit dispos menu.
extern "C" fn kizuna_select_dispos_handler_fn(_this: *const u8, label: i32, _method: *const u8) {
    println!("[PhotoMode+] SelectDisposMenu return handler: label={}", label);
    unsafe {
        if label == 2 {
            VANILLA_MENU_PENDING = VanillaMenuPending::EditDispos;
        } else {
            println!("[PhotoMode+]   Ignoring label {}", label);
        }
    }
}

/// Create a fresh ReturnHandler delegate for SelectDisposMenu.
/// Same pattern as get_kizuna_return_handler — fresh delegate, cached MethodInfo.
unsafe fn get_kizuna_select_return_handler() -> *const u8 {
    // Lazily resolve class and create MethodInfo (once)
    if SELECT_DISPOS_HANDLER_CLASS.is_null() {
        let handler_class = Il2CppClass::from_name("App", "PhotographSelectDisposMenu/ReturnHandler")
            .or_else(|_| Il2CppClass::from_name("App", "PhotographSelectDisposMenu.ReturnHandler"));

        if let Ok(class) = handler_class {
            SELECT_DISPOS_HANDLER_CLASS = class as *const _ as *const u8;

            let layout = std::alloc::Layout::from_size_align(0x60, 8).unwrap();
            let fake_mi = std::alloc::alloc_zeroed(layout);
            *(fake_mi.add(0x00) as *mut usize) = kizuna_select_dispos_handler_fn as usize;
            *(fake_mi.add(0x18) as *mut usize) = class as *const _ as usize; // klass
            // slot=0, parameters_count=0 — both left as zero from alloc_zeroed
            SELECT_DISPOS_HANDLER_METHOD_INFO = fake_mi as *const u8;
            println!("[PhotoMode+] Created SelectDispos ReturnHandler MethodInfo");
        } else {
            println!("[PhotoMode+] WARNING: Could not find SelectDisposMenu.ReturnHandler class");
            return std::ptr::null();
        }
    }

    // Create a FRESH delegate each time
    // Use the game's .ctor which sets method_ptr, m_target (with GC barrier), and method.
    let class = &*(SELECT_DISPOS_HANDLER_CLASS as *const Il2CppClass);
    let obj = alloc_object(class);
    select_dispos_return_handler_ctor(obj, obj, SELECT_DISPOS_HANDLER_METHOD_INFO, None);
    obj
}

// ============================================
// Vanilla menu openers (bind directly to HubSequence)
// ============================================

/// Open the vanilla PhotographSelectDisposMenu (slot selector with character portraits).
pub unsafe fn open_slot_selector(hub_sequence: *const u8) {
    if !KIZUNA.photo_ready || KIZUNA.dispos_manager.is_null() || KIZUNA.all_menu_content.is_null() {
        println!("[PhotoMode+] Cannot open slot selector: not ready");
        return;
    }

    let return_handler = get_kizuna_select_return_handler();
    if return_handler.is_null() {
        println!("[PhotoMode+] Cannot open slot selector: no return handler");
        return;
    }

    // Show aura effects at all locator positions (vanilla does this in OpenSelectDisposMenu)
    dispos_manager_dispos_effect_fade_in(KIZUNA.dispos_manager, false, None);

    println!("[PhotoMode+] Opening slot selector...");
    photo_select_dispos_menu_content_create_bind(
        hub_sequence,
        KIZUNA.all_menu_content,
        std::ptr::null(), // no camera controller
        KIZUNA.dispos_manager,
        return_handler,
        None,
    );
    println!("[PhotoMode+] Slot selector opened");
}

/// Open the vanilla PhotographEditDisposMenu (character/pose/acc/weapon).
pub unsafe fn open_edit_dispos_menu(hub_sequence: *const u8) {
    if !KIZUNA.photo_ready || KIZUNA.dispos_manager.is_null() || KIZUNA.all_menu_content.is_null() {
        println!("[PhotoMode+] Cannot open edit menu: not ready");
        return;
    }

    // Diagnostic: check m_CurrentDisposInfo and m_Flag before opening
    let mgr = KIZUNA.dispos_manager;
    let list_ptr = *(mgr.add(0x10) as *const *const u8); // m_DisposInfoList
    let current_info = *(mgr.add(0x18) as *const *const u8); // m_CurrentDisposInfo
    println!("[PhotoMode+] EditDispos pre-check: mgr={:p} list={:p} currentInfo={:p}",
        mgr, list_ptr, current_info);

    if current_info.is_null() {
        // m_CurrentDisposInfo is null — try to fix by setting to first item
        if !list_ptr.is_null() {
            let list_size = *(list_ptr.add(0x18) as *const i32);
            println!("[PhotoMode+] WARNING: m_CurrentDisposInfo is null! list_size={}", list_size);
            if list_size > 0 {
                let items = *(list_ptr.add(0x10) as *const *const u8);
                let first = *(items.add(0x20) as *const *const u8);
                println!("[PhotoMode+] Fixing: setting m_CurrentDisposInfo to list[0]={:p}", first);
                write_managed_field(mgr, 0x18, first);
            } else {
                println!("[PhotoMode+] Cannot fix: DisposInfoList is empty");
                return;
            }
        } else {
            println!("[PhotoMode+] Cannot fix: DisposInfoList is null");
            return;
        }
    } else {
        // Check m_Flag (offset 0x68 in PhotographDisposInfo)
        let m_flag = *(current_info.add(0x68) as *const *const u8);
        println!("[PhotoMode+] currentInfo.m_Flag={:p}", m_flag);
        if m_flag.is_null() {
            println!("[PhotoMode+] WARNING: m_Flag is null on currentInfo — DisposInfo may be GC'd!");
            // Try to re-set from list[0]
            if !list_ptr.is_null() {
                let list_size = *(list_ptr.add(0x18) as *const i32);
                if list_size > 0 {
                    let items = *(list_ptr.add(0x10) as *const *const u8);
                    let first = *(items.add(0x20) as *const *const u8);
                    let first_flag = *(first.add(0x68) as *const *const u8);
                    println!("[PhotoMode+] list[0]={:p} list[0].m_Flag={:p}", first, first_flag);
                    if !first.is_null() && !first_flag.is_null() {
                        println!("[PhotoMode+] Fixing: setting m_CurrentDisposInfo to list[0]");
                        write_managed_field(mgr, 0x18, first);
                    } else {
                        println!("[PhotoMode+] Cannot fix: list[0] or its m_Flag also null");
                        return;
                    }
                }
            }
        }
    }

    let return_handler = get_kizuna_return_handler();
    println!("[PhotoMode+] Opening edit dispos menu...");

    photo_edit_dispos_menu_content_create_bind(
        hub_sequence,
        KIZUNA.all_menu_content,
        KIZUNA.dispos_manager,
        return_handler,
        None,
    );
    println!("[PhotoMode+] Edit dispos menu opened");
}

/// Open a submenu based on the label from the edit dispos menu's ReturnHandler.
///   3=Character, 4=BodyAcc, 5=FaceAcc, 6=Pose, 7=ScarfColor, 8=Weapon
pub unsafe fn open_submenu(hub_sequence: *const u8, label: i32) {
    if !KIZUNA.photo_ready || KIZUNA.dispos_manager.is_null() || KIZUNA.all_menu_content.is_null() {
        println!("[PhotoMode+] Cannot open submenu {}: not ready", label);
        return;
    }

    println!("[PhotoMode+] Opening submenu for label {}...", label);
    match label {
        3 => {
            photo_char_menu_content_create_bind(
                hub_sequence, KIZUNA.all_menu_content, KIZUNA.dispos_manager, None,
            );
            println!("[PhotoMode+] Character selection menu opened");
        }
        4 => {
            photo_body_acc_menu_content_create_bind(
                hub_sequence, KIZUNA.all_menu_content, KIZUNA.dispos_manager, None,
            );
            println!("[PhotoMode+] Body accessory menu opened");
        }
        5 => {
            photo_face_acc_menu_content_create_bind(
                hub_sequence, KIZUNA.all_menu_content, KIZUNA.dispos_manager, None,
            );
            println!("[PhotoMode+] Face accessory menu opened");
        }
        6 => {
            photo_pause_menu_content_create_bind(
                hub_sequence, KIZUNA.all_menu_content, KIZUNA.dispos_manager, None,
            );
            println!("[PhotoMode+] Pose selection menu opened");
        }
        7 => {
            photo_scarf_color_menu_content_create_bind(
                hub_sequence, KIZUNA.all_menu_content, KIZUNA.dispos_manager, None,
            );
            println!("[PhotoMode+] Scarf color menu opened");
        }
        8 => {
            photo_weapon_menu_content_create_bind(
                hub_sequence, KIZUNA.all_menu_content, KIZUNA.dispos_manager, None,
            );
            println!("[PhotoMode+] Weapon selection menu opened");
        }
        _ => {
            println!("[PhotoMode+] Unknown submenu label: {}", label);
            return;
        }
    }
    VANILLA_MENU_PENDING = VanillaMenuPending::SubmenuClosed;
}

// ============================================
// Dummy UnitAccDataSet (crash prevention)
// ============================================

/// Create a dummy AccessoryData with the given Kind value.
/// AccessoryData layout (from dump.cs, inherits StructData<AccessoryData>):
///   0x20: _Aid_k__BackingField (Il2CppString*)
///   0x9C: _Kind_k__BackingField (i32: Body=0, Head=1, Face=2, Back=3)
unsafe fn create_dummy_accessory_data(kind: i32) -> *const u8 {
    let class = Il2CppClass::from_name("App", "AccessoryData")
        .expect("[PhotoMode+] Failed to find AccessoryData class");
    let obj = alloc_object(class);

    // Set Aid to "AID_無し" (none) — the standard "no accessory" sentinel
    let aid: &Il2CppString = "AID_無し".into();
    write_managed_field(obj, 0x20, aid as *const Il2CppString as *const u8);

    // Set Kind (Body=0, Face=2) — primitive, no barrier needed
    *(obj.add(0x9C) as *mut i32) = kind;

    obj
}

/// Create a fresh dummy UnitAccDataSet with properly initialized AccessoryData fields.
/// Fresh allocation each call — never cache managed objects in Rust statics (GC can't see them).
/// Layout (from dump.cs PhotographTopSequence.UnitAccDataSet):
///   0x10: Pid (Il2CppString*)
///   0x18: BodyAccData (AccessoryData*)
///   0x20: FaceAccData (AccessoryData*)
///   0x28: m_RecordPid (Il2CppString*)
///   0x30: m_RecordBodyAccData (AccessoryData*)
///   0x38: m_RecordFaceAccData (AccessoryData*)
pub unsafe fn create_dummy_acc_data_set() -> *const u8 {
    // Try IL2CPP nested class name formats
    let obj = if let Ok(c) = Il2CppClass::from_name("App", "PhotographTopSequence/UnitAccDataSet") {
        alloc_object(c)
    } else if let Ok(c) = Il2CppClass::from_name("App", "PhotographTopSequence.UnitAccDataSet") {
        alloc_object(c)
    } else if let Ok(c) = Il2CppClass::from_name("", "PhotographTopSequence.UnitAccDataSet") {
        alloc_object(c)
    } else {
        println!("[PhotoMode+] WARNING: Could not find UnitAccDataSet class, using raw alloc");
        let layout = std::alloc::Layout::from_size_align(64, 8).unwrap();
        std::alloc::alloc_zeroed(layout) as *const u8
    };

    // Create proper AccessoryData objects — SetUpCharacter dereferences these
    // to read _Kind_k__BackingField, so they MUST not be null.
    let body_acc = create_dummy_accessory_data(0); // Kind::Body = 0
    let face_acc = create_dummy_accessory_data(2); // Kind::Face = 2

    // Set Pid
    let empty: &Il2CppString = "".into();
    let empty_ptr = empty as *const Il2CppString as *const u8;
    write_managed_field(obj, 0x10, empty_ptr);

    // Set BodyAccData and FaceAccData
    write_managed_field(obj, 0x18, body_acc);
    write_managed_field(obj, 0x20, face_acc);

    // Set record fields too (SaveAccDataSet/LoadAccDataSet read these)
    write_managed_field(obj, 0x28, empty_ptr);
    write_managed_field(obj, 0x30, body_acc);
    write_managed_field(obj, 0x38, face_acc);

    obj
}

// ============================================
// PhotographTopSequence Singleton
// ============================================

/// Cached pointer to our constructed PhotographTopSequence singleton.
/// Set during init, cleared during cleanup.
static mut KIZUNA_PHOTO_TOP_SEQUENCE: *const u8 = std::ptr::null();

/// Create a minimal PhotographTopSequence singleton so that:
/// 1. get_Instance() returns non-null (fixes mascot path crash in SetUpCharacter/InitCharacter)
/// 2. MascotBodyAccData/MascotFaceAccData fields are valid (mascot reads offset 0x88/0x90)
/// 3. m_UnitAccDataSetList is a valid empty List (GetAccDataSet hook handles null returns)
///
/// The singleton static field (s_Instance) lives in the parent class
/// SingletonProcInst<PhotographTopSequence>'s static_fields area at offset 0.
pub unsafe fn create_photograph_top_sequence_singleton() {
    if !KIZUNA_PHOTO_TOP_SEQUENCE.is_null() {
        println!("[PhotoMode+] PhotographTopSequence singleton already exists");
        return;
    }

    let class = match Il2CppClass::from_name("App", "PhotographTopSequence") {
        Ok(c) => c,
        Err(_) => {
            println!("[PhotoMode+] ERROR: Could not find PhotographTopSequence class");
            return;
        }
    };

    // Allocate and call .ctor (creates internal List<UnitAccDataSet>, calls ProcInst.ctor)
    let obj = alloc_object(class);
    photograph_top_sequence_ctor(obj, None);
    println!("[PhotoMode+] PhotographTopSequence allocated at {:p}", obj);

    // Pre-populate m_SelectAreaData (offset 0x80) with UnitAccDataSet for all player units.
    // This mirrors what vanilla StartSequence does via UnitFor.Each(9, callback).
    // Without this, GetAccDataSet's call_original crashes enumerating the empty list
    // when the vanilla PhotographSelectCharacterMenu scrolls to a new character (OnSelect).
    populate_unit_acc_data_sets(obj);

    // Set dummy MascotBodyAccData (0x88) and MascotFaceAccData (0x90)
    // InitCharacter's mascot path reads these directly from the singleton
    // MUST use write_managed_field for GC write barriers
    let mascot_body = create_dummy_accessory_data(0); // Kind::Body = 0
    let mascot_face = create_dummy_accessory_data(2); // Kind::Face = 2
    write_managed_field(obj, 0x88, mascot_body);
    write_managed_field(obj, 0x90, mascot_face);
    println!("[PhotoMode+]   MascotBodyAccData={:p} MascotFaceAccData={:p}", mascot_body, mascot_face);

    // Set the singleton static field: parent class's static_fields[0]
    // SingletonProcInst<PhotographTopSequence> is the direct parent of PhotographTopSequence
    let parent_class = &*class._1.parent;
    let static_fields = parent_class.static_fields as *mut *const u8;
    if static_fields.is_null() {
        println!("[PhotoMode+] WARNING: parent static_fields is null, cannot set singleton");
        return;
    }
    *static_fields = obj;
    gc_write_barrier(static_fields as *const u8);
    println!("[PhotoMode+] Set s_Instance at {:p} -> {:p}", static_fields, obj);

    KIZUNA_PHOTO_TOP_SEQUENCE = obj;
    KIZUNA.gc_top_sequence = GcHandle::root(obj);
    println!("[PhotoMode+] TopSequence GC-rooted (handle={})", KIZUNA.gc_top_sequence);

    println!("[PhotoMode+] PhotographTopSequence singleton ready");
}

/// Pre-populate the PhotographTopSequence's m_SelectAreaData list (offset 0x80)
/// with UnitAccDataSet entries for every player unit. This mirrors vanilla's
/// StartSequence → <StartSequence>b__25_0 callback which calls UnitFor.Each(9, ...).
///
/// With a fully populated list, the original GetAccDataSet (inside call_original!)
/// finds matching entries by PID and never hits stale/freed memory.
unsafe fn populate_unit_acc_data_sets(top_seq: *const u8) {
    let list_ptr = *(top_seq.add(0x80) as *const *mut u8);
    if list_ptr.is_null() {
        println!("[PhotoMode+] WARNING: m_SelectAreaData list is null, cannot populate");
        return;
    }

    // Find UnitAccDataSet class and List.Add method
    let acc_class = match Il2CppClass::from_name("App", "PhotographTopSequence/UnitAccDataSet") {
        Ok(c) => c,
        Err(_) => {
            println!("[PhotoMode+] WARNING: Could not find UnitAccDataSet class");
            return;
        }
    };

    let list_obj = &mut *(list_ptr as *mut unity::system::List<Il2CppString>);
    let add_method = match list_obj.get_class().get_methods().iter()
        .find(|m| m.get_name() == Some(String::from("Add")))
    {
        Some(m) => m,
        None => {
            println!("[PhotoMode+] WARNING: Could not find List.Add method");
            return;
        }
    };
    let add_fn: extern "C" fn(*mut u8, *const u8, &unity::il2cpp::method::MethodInfo) =
        std::mem::transmute(add_method.method_ptr);

    // Iterate Player (0) + Absent (3) forces — matches vanilla's UnitFor::Each(9, ...)
    // where 9 = 0b1001 = bitmask for Player | Absent.
    // Absent = benched characters who are recruited but not in the active party.
    // The vanilla SelectCharacterMenu can scroll to any owned character.
    let mut count = 0u32;
    const FORCE_PLAYER: i32 = 0;
    const FORCE_ABSENT: i32 = 3;
    for &force_type in &[FORCE_PLAYER, FORCE_ABSENT] {
        let force = UnitPool::get_force(force_type);
        for unit in force.iter() {
            let unit_ptr = unit as *const _ as *const u8;

            // Allocate UnitAccDataSet and call .ctor(unit) — reads PID + accessories
            let acc_obj = alloc_object(acc_class);
            unit_acc_data_set_ctor(acc_obj, unit_ptr, None);

            // Add to the list
            add_fn(list_ptr, acc_obj, add_method);
            count += 1;
        }
    }

    println!("[PhotoMode+] Populated m_SelectAreaData with {} unit entries (Player+Absent)", count);
}

/// Clear the PhotographTopSequence singleton.
/// Sets s_Instance back to null to avoid stale state between sessions.
pub unsafe fn clear_photograph_top_sequence_singleton() {
    if KIZUNA_PHOTO_TOP_SEQUENCE.is_null() {
        return;
    }

    if let Ok(class) = Il2CppClass::from_name("App", "PhotographTopSequence") {
        let parent_class = &*class._1.parent;
        let static_fields = parent_class.static_fields as *mut *const u8;
        if !static_fields.is_null() {
            *static_fields = std::ptr::null();
            println!("[PhotoMode+] Cleared PhotographTopSequence s_Instance");
        }
    }

    KIZUNA_PHOTO_TOP_SEQUENCE = std::ptr::null();
    KIZUNA.gc_top_sequence.free();
}

/// Free all GC handles for kizuna photo objects.
/// Called during kizuna mode cleanup to allow GC to collect everything.
pub unsafe fn free_all_gc_handles() {
    KIZUNA.gc_dispos_manager.free();
    KIZUNA.gc_spot_data.free();
    KIZUNA.gc_all_menu_content.free();
    KIZUNA.gc_top_sequence.free();
    println!("[PhotoMode+] All GC handles freed");
}

// ============================================
// Fake PhotographSpotData
// ============================================

/// Create a fake PhotographSpotData with 2 locator slots.
/// Layout (from dump.cs PhotographSpotData : StructData<PhotographSpotData>):
///   0x00-0x0F: Il2CppObject header (16 bytes)
///   0x10-0x1F: StructDataBase fields (16 bytes)
///   0x20: Name (Il2CppString*)
///   0x28: MID (Il2CppString*)
///   0x30: ConditionCid (Il2CppString*)
///   0x38: LocatorCount (i32)
///   0x3C: padding
///   0x40: PauseGroupNameList1 (string[])
///   0x48: PauseGroupNameList2 (string[])
///   0x50: PauseGroupNameList3 (string[])
///   0x58: PauseGroupNameList4 (string[])
unsafe fn create_fake_spot_data() -> *const u8 {
    let class = Il2CppClass::from_name("App", "PhotographSpotData")
        .expect("[PhotoMode+] Failed to find PhotographSpotData class");
    let spot = alloc_object(class);
    photograph_spot_data_ctor(spot, None); // init StructData base

    // Set Name
    let name: &Il2CppString = "KizunaSpot".into();
    write_managed_field(spot, 0x20, name as *const Il2CppString as *const u8);

    // Set MID (empty)
    let empty: &Il2CppString = "".into();
    let empty_ptr = empty as *const Il2CppString as *const u8;
    write_managed_field(spot, 0x28, empty_ptr);

    // Set ConditionCid (empty)
    write_managed_field(spot, 0x30, empty_ptr);

    // Set LocatorCount = 4 (3 human + 1 mascot) — primitive, no barrier
    *(spot.add(0x38) as *mut i32) = 4;

    // Create pause group name arrays
    let human_groups = create_pause_group_array();     // 基本, 勝利, 紋章士
    let mascot_groups = create_mascot_pause_group_array(); // マスコット
    write_managed_field(spot, 0x40, human_groups);  // PauseGroupNameList1
    write_managed_field(spot, 0x48, human_groups);  // PauseGroupNameList2
    write_managed_field(spot, 0x50, human_groups);  // PauseGroupNameList3
    write_managed_field(spot, 0x58, mascot_groups);  // PauseGroupNameList4 (mascot)

    println!("[PhotoMode+] Created fake PhotographSpotData at {:p}", spot);
    spot
}

/// Create a string[] with all pose group names for kizuna photo mode.
/// Returns a pointer to an Il2CppArray<Il2CppString>.
///
/// Merged pose groups — 拠点_裏庭 is the superset of 拠点/拠点_座る有/拠点_プール,
/// so we use it alone to get all hub poses (incl. sit + exercises) without duplicates.
/// 拠点_椅子 has 7 unique chair/eating poses not found elsewhere.
/// Total: 171 unique poses across 5 groups (verified via PhotographSpot.xml analysis).
///
/// Flag notes from PhotographDisposInfo.ctor:
///   "紋章士" → flag 0x08 (emblem character ID list)
///   "マスコット" → flag 0x10 (mascot mode — skips UnitFor.Each, adds PID_ソラ only)
///   "拠点_椅子" → flag 0x20 (chair sitting poses)
/// Only "マスコット" is dangerous (changes character enumeration), kept on slot 4 only.
pub(crate) unsafe fn create_pause_group_array() -> *const u8 {
    let groups: [&Il2CppString; 5] = [
        "基本".into(),        // 97 poses (basic expressions & actions)
        "拠点_裏庭".into(),   // 25 poses (superset: hub + sit + exercises + pool)
        "拠点_椅子".into(),   // 7 poses (unique: chair sitting, eating reactions)
        "勝利".into(),        // 20 poses (weapon victory poses)
        "紋章士".into(),      // 22 poses (emblem-only, filtered by game)
    ];

    use unity::il2cpp::object::{Array, ArrayInstantiator};
    let arr = Array::<&mut Il2CppString>::new(groups.len())
        .expect("[PhotoMode+] Failed to create string array");
    let arr_ptr = arr as *mut _ as *mut u8;
    for (i, group) in groups.iter().enumerate() {
        write_managed_field(arr_ptr, 0x20 + i * 8, *group as *const Il2CppString as *const u8);
    }
    arr_ptr as *const u8
}

/// Create a string[] with mascot-only pose group for slot 4.
pub(crate) unsafe fn create_mascot_pause_group_array() -> *const u8 {
    let groups: [&Il2CppString; 1] = [
        "マスコット".into(),
    ];

    use unity::il2cpp::object::{Array, ArrayInstantiator};
    let arr = Array::<&mut Il2CppString>::new(1)
        .expect("[PhotoMode+] Failed to create mascot string array");
    let arr_ptr = arr as *mut _ as *mut u8;
    write_managed_field(arr_ptr, 0x20, groups[0] as *const Il2CppString as *const u8);
    arr_ptr as *const u8
}

// ============================================
// Kizuna Photo Mode Lifecycle
// ============================================

/// Populate a DisposInfo's m_CharacterIdList from the Player force if empty.
/// The ctor uses UnitFor.Each(9, ...) which iterates Player + Absent forces.
/// In kizuna context from the world map, units should be found — but as a safety
/// net, if the list only has the null sentinel, we populate from Player force.
///
/// List layout: first element is null (sentinel used by RandomDispos to offset index by 1).
/// So "empty" means list.size == 1 (just the null sentinel).
unsafe fn populate_character_list_if_empty(dispos_info: *const u8) {
    // m_CharacterIdList at offset 0x78
    let char_list_ptr = *(dispos_info.add(0x78) as *const *mut u8);
    if char_list_ptr.is_null() {
        println!("[PhotoMode+] WARNING: m_CharacterIdList is null");
        return;
    }

    // Check list size (offset 0x18 in List<T>)
    let current_size = *(char_list_ptr.add(0x18) as *const u32);
    if current_size > 1 {
        // Already populated (has more than just the null sentinel)
        println!("[PhotoMode+] Character list already has {} entries, skipping", current_size);
        return;
    }

    println!("[PhotoMode+] Character list empty (size={}), populating from Player force...", current_size);

    // Get the List's class for calling Add via reflection.
    let list_obj = &mut *(char_list_ptr as *mut unity::system::List<Il2CppString>);
    let add_method = list_obj.get_class().get_methods().iter()
        .find(|m| m.get_name() == Some(String::from("Add")));

    let (add_fn_ptr, add_mi_ptr) = if let Some(method) = add_method {
        (method.method_ptr, *method as *const unity::il2cpp::method::MethodInfo)
    } else {
        println!("[PhotoMode+] WARNING: Could not find List<string>.Add method");
        return;
    };

    let add_fn = std::mem::transmute::<_, extern "C" fn(*mut u8, &'static Il2CppString, *const u8)>(add_fn_ptr);

    // Iterate Player force (type 0) to get character PIDs
    let force = UnitPool::get_force(ForceType::Player as i32);
    let mut count = 0u32;
    for unit in force.iter() {
        let pid = unit.get_pid();
        add_fn(char_list_ptr as *mut u8, pid, add_mi_ptr as *const u8);
        count += 1;
    }

    println!("[PhotoMode+] Added {} player character PIDs to list (new size={})",
        count, *(char_list_ptr.add(0x18) as *const u32));
}

/// Initialize kizuna photo mode.
/// Creates fake spot data, locator GOs, allocates DisposManager, and starts
/// async resource loading. SetUp is deferred to tick_kizuna_photo_init after
/// resources finish loading (SetUp needs the loaded AnimatorOverrideControllers
/// to build the m_AnimeControllerDic dictionary).
pub unsafe fn init_kizuna_photo() {
    if KIZUNA.photo_ready || !KIZUNA.dispos_manager.is_null() {
        println!("[PhotoMode+] Kizuna photo already initialized, skipping");
        return;
    }

    println!("[PhotoMode+] Initializing kizuna photo mode...");

    // Detect the actual kizuna environment scene by enumerating all loaded Unity scenes.
    // During kizuna, multiple scenes are loaded — the hub root + the kizuna environment.
    // We want the environment scene name (not "Hub_Solanel" which is just the hub shell).
    if SESSION.zone.is_none() {
        use crate::bindings::{scene_manager_get_scene_count, scene_manager_get_scene_at, scene_get_name};
        let scene_count = scene_manager_get_scene_count(None);
        println!("[PhotoMode+] Loaded scenes ({}):", scene_count);
        let mut best_zone: Option<String> = None;
        for i in 0..scene_count {
            let handle = scene_manager_get_scene_at(i, None);
            if let Some(name) = scene_get_name(&handle, None) {
                let s = name.to_string();
                println!("[PhotoMode+]   [{}] {}", i, s);
                // Pick the first scene that isn't a hub root or system scene
                if best_zone.is_none() && !s.is_empty()
                    && !s.starts_with("Hub_") && !s.starts_with("Startup")
                    && s != "DontDestroyOnLoad"
                {
                    best_zone = Some(s.clone());
                }
            }
        }
        // Fallback: use hub scene name with Kizuna_ prefix
        let zone = best_zone.unwrap_or_else(|| {
            hub_variable_get_current_scene_name(None)
                .map(|n| n.to_string().replace("Hub_", "Kizuna_"))
                .unwrap_or_else(|| "unknown".to_string())
        });
        println!("[PhotoMode+] Zone: {}", zone);
        SESSION.zone = Some(zone);
    }

    // Step 1: Create fake spot data (stored for SetUp later)
    let spot_data = create_fake_spot_data();
    KIZUNA.spot_data = spot_data;
    KIZUNA.gc_spot_data = GcHandle::root(spot_data);
    println!("[PhotoMode+] SpotData GC-rooted (handle={})", KIZUNA.gc_spot_data);

    // Step 3: Create locator GameObjects
    let spot_root = crate::locators::create_locator_game_objects();
    KIZUNA.spot_root = spot_root;

    // Step 4: Allocate and construct PhotographDisposManager
    let manager_class = Il2CppClass::from_name("App", "PhotographDisposManager")
        .expect("[PhotoMode+] Failed to find PhotographDisposManager class");
    let manager = alloc_object(manager_class);
    dispos_manager_ctor(manager, None);
    KIZUNA.dispos_manager = manager;
    KIZUNA.gc_dispos_manager = GcHandle::root(manager);
    println!("[PhotoMode+] DisposManager allocated at {:p} (GC handle={})", manager, KIZUNA.gc_dispos_manager);

    // Step 5: Start async resource loading (effects + animator controllers + UI prefab)
    // Only load once per session — repeated load/unload cycles corrupt static state
    if !KIZUNA.resources_loaded {
        println!("[PhotoMode+] Starting resource loading (first time)...");
        dispos_manager_load_resource(None);
        photo_menu_content_load_resource(None);
        println!("[PhotoMode+] Also loading AllMenuContent UI prefab...");
    } else {
        println!("[PhotoMode+] Resources already loaded, skipping load");
    }

    // SetUp will be called in tick_kizuna_photo_init after resources finish loading
    KIZUNA.photo_init_frame = 0;
    println!("[PhotoMode+] Kizuna photo init started, waiting for resources...");
}

/// Tick during init: poll resource loading, call SetUp when ready, mark complete.
/// Returns true when initialization is complete.
pub unsafe fn tick_kizuna_photo_init() -> bool {
    if KIZUNA.photo_ready {
        return true;
    }

    if KIZUNA.dispos_manager.is_null() {
        return false;
    }

    KIZUNA.photo_init_frame += 1;

    // Phase 1: Wait for ALL resources to finish loading (DisposManager + AllMenuContent)
    if !KIZUNA.resources_loaded {
        let dispos_loading = dispos_manager_is_loading_resource(None);
        let menu_loading = photo_menu_content_is_loading_resource(None);
        if dispos_loading || menu_loading {
            if KIZUNA.photo_init_frame % 30 == 0 {
                println!("[PhotoMode+] Still loading resources... dispos={} menu={} (frame {})",
                    dispos_loading, menu_loading, KIZUNA.photo_init_frame);
            }
            return false;
        }
        KIZUNA.resources_loaded = true;
        println!("[PhotoMode+] Resources loaded and cached for session");
    }

    // Phase 2: Call SetUp once resources are loaded (one-shot via KIZUNA.spot_data guard)
    if !KIZUNA.spot_data.is_null() {
        println!("[PhotoMode+] Resources loaded! Calling SetUp...");

        // SetUp builds the anime controller dict from ResourceManager,
        // creates DisposInfos via ctor (with the populated dict),
        // and instantiates effect GOs from loaded prefabs.
        dispos_manager_setup(KIZUNA.dispos_manager, KIZUNA.spot_data, KIZUNA.spot_root, None);

        // Check how many DisposInfos were created
        // List<PhotographDisposInfo> stores pointers (IL2CPP reference type),
        // so we read them manually from the items array rather than using
        // List<T> indexing which assumes inline struct stride.
        let list_ptr = *(KIZUNA.dispos_manager.add(0x10) as *const *const u8);
        let list_size = *(list_ptr.add(0x18) as *const i32);
        let items_ptr = *(list_ptr.add(0x10) as *const *const u8); // _items array
        println!("[PhotoMode+] SetUp created {} DisposInfos", list_size);

        // Safety net: populate character lists if ctor left them empty
        for i in 0..list_size as usize {
            let info_ptr = *(items_ptr.add(0x20 + i * 8) as *const *const u8);
            if !info_ptr.is_null() {
                populate_character_list_if_empty(info_ptr);
            }
        }

        // Clear spot data to prevent re-calling SetUp
        KIZUNA.spot_data = std::ptr::null();
        KIZUNA.gc_spot_data.free();
        println!("[PhotoMode+] SetUp complete, SpotData GC handle freed");
    }

    // Phase 3: Wait for any async character loading to finish
    let chars_loading = dispos_manager_is_loading_character(KIZUNA.dispos_manager, None);
    if chars_loading {
        if KIZUNA.photo_init_frame % 30 == 0 {
            println!("[PhotoMode+] Still loading characters... (frame {})", KIZUNA.photo_init_frame);
        }
        return false;
    }

    // Phase 4: Create AllMenuContent if not yet created
    if KIZUNA.all_menu_content.is_null() {
        println!("[PhotoMode+] Creating AllMenuContent UI...");
        let menu_content = photo_menu_content_create(None);
        if menu_content.is_null() {
            println!("[PhotoMode+] WARNING: AllMenuContent.Create() returned null");
        } else {
            KIZUNA.all_menu_content = menu_content;
            KIZUNA.gc_all_menu_content = GcHandle::root(menu_content);
            println!("[PhotoMode+] AllMenuContent created at {:p} (GC handle={})", menu_content, KIZUNA.gc_all_menu_content);
        }
    }

    // Phase 5: Discover map locators for hopping (one-time scan)
    if KIZUNA.locators.is_empty() {
        crate::locators::discover_locators();
    }

    KIZUNA.photo_ready = true;
    println!("[PhotoMode+] Kizuna photo mode ready! (took {} frames)", KIZUNA.photo_init_frame);

    // Note: No IK init here — characters aren't placed until the user spawns them
    // via the vanilla character select menu. IK is re-enabled when PMS is restored
    // after vanilla menu navigation (see photograph_start_sequence_hook).

    true
}

/// Get the current DisposInfo's character ID list size.
/// Returns 0 if anything is null.
unsafe fn current_dispos_char_count() -> u32 {
    if KIZUNA.dispos_manager.is_null() { return 0; }
    let current_info = *(KIZUNA.dispos_manager.add(0x18) as *const *const u8);
    if current_info.is_null() { return 0; }
    // m_CharacterIdList is at offset 0x78 in PhotographDisposInfo
    let char_id_list = *(current_info.add(0x78) as *const *const u8);
    if char_id_list.is_null() { return 0; }
    // List<T>._size is at offset 0x18
    *(char_id_list.add(0x18) as *const u32)
}

/// Spawn a random character on the current slot.
pub unsafe fn spawn_random_character() {
    if !KIZUNA.photo_ready || KIZUNA.dispos_manager.is_null() {
        println!("[PhotoMode+] Cannot spawn: kizuna photo not ready");
        return;
    }

    // Don't call RandomDispos while a previous character is still loading.
    // RandomDispos accesses the current character model which may be null mid-load,
    // causing a null pointer crash inside the function.
    if dispos_manager_is_loading_character(KIZUNA.dispos_manager, None) {
        return;
    }

    // RandomDispos reads m_CharacterIdList._size - 1 as upper bound for Random.GetValue,
    // then accesses _items[result + 1] (skipping null sentinel at index 0).
    // Need at least 2 entries (null sentinel + one real PID) to avoid out-of-bounds.
    let char_count = current_dispos_char_count();
    if char_count <= 1 {
        println!("[PhotoMode+] Cannot spawn: character ID list too small (size={})", char_count);
        return;
    }
    println!("[PhotoMode+] Spawning random character (pool size={})...", char_count - 1);
    dispos_manager_random_dispos(KIZUNA.dispos_manager, None);
    println!("[PhotoMode+] Random dispos called");
}

/// Get the current DisposManager slot index (0-based).
/// Compares m_CurrentDisposInfo pointer against list entries.
pub unsafe fn get_current_slot_index() -> i32 {
    if KIZUNA.dispos_manager.is_null() { return 0; }
    let current_info = *(KIZUNA.dispos_manager.add(0x18) as *const *const u8);
    let list_ptr = *(KIZUNA.dispos_manager.add(0x10) as *const *const u8);
    if current_info.is_null() || list_ptr.is_null() { return 0; }
    let list_size = *(list_ptr.add(0x18) as *const i32);
    let items_ptr = *(list_ptr.add(0x10) as *const *const u8);
    for i in 0..list_size as usize {
        let info_ptr = *(items_ptr.add(0x20 + i * 8) as *const *const u8);
        if info_ptr == current_info {
            return i as i32;
        }
    }
    0
}

/// Cycle to the next character slot.
pub unsafe fn next_slot() {
    if !KIZUNA.photo_ready || KIZUNA.dispos_manager.is_null() {
        return;
    }
    dispos_manager_change_dispos(KIZUNA.dispos_manager, true, true, None);
    println!("[PhotoMode+] Switched to next slot");
}

/// Cycle to the previous character slot.
pub unsafe fn prev_slot() {
    if !KIZUNA.photo_ready || KIZUNA.dispos_manager.is_null() {
        return;
    }
    dispos_manager_change_dispos(KIZUNA.dispos_manager, true, false, None);
    println!("[PhotoMode+] Switched to prev slot");
}

/// Check if the current DisposInfo slot has a character set up.
unsafe fn current_slot_has_character() -> bool {
    if KIZUNA.dispos_manager.is_null() { return false; }
    let current_info = *(KIZUNA.dispos_manager.add(0x18) as *const *const u8);
    if current_info.is_null() { return false; }
    // m_CurrentCharacterId at offset 0x80 in PhotographDisposInfo
    let char_id = *(current_info.add(0x80) as *const *const u8);
    !char_id.is_null()
}

/// Open the pose selection menu using the game's real UI.
pub unsafe fn open_pose_menu(hub_sequence: *const u8) {
    if !KIZUNA.photo_ready || KIZUNA.dispos_manager.is_null() || KIZUNA.all_menu_content.is_null() {
        println!("[PhotoMode+] Cannot open pose menu: not ready");
        return;
    }
    if is_kizuna_menu_active() {
        println!("[PhotoMode+] Menu already open, skipping");
        return;
    }
    if !current_slot_has_character() {
        println!("[PhotoMode+] Cannot open pose menu: no character on current slot");
        return;
    }

    println!("[PhotoMode+] Opening pose selection menu...");

    photo_pause_menu_content_create_bind(
        hub_sequence,
        KIZUNA.all_menu_content,
        KIZUNA.dispos_manager,
        None,
    );

    // Pose menu is a vanilla menu bound to PhotographSequence — treated as VanillaMenus state
    println!("[PhotoMode+] Pose menu opened");
}

/// Cleanup kizuna photo mode.
/// Called when exiting FreeCam in kizuna context.
/// Resources (effects, animator controllers, UI prefab) are kept loaded for the session
/// to avoid corruption from repeated load/unload cycles.
pub unsafe fn cleanup_kizuna_photo() {
    if !KIZUNA.dispos_manager.is_null() {
        println!("[PhotoMode+] Cleaning up kizuna photo mode...");

        // End destroys weapons on all slots
        dispos_manager_end(KIZUNA.dispos_manager, None);

        // Do NOT call UnloadResource — repeated load/unload cycles corrupt static state.
        // Instead, reset the loaded flag so LoadResource re-checks on next scene entry.
        // LoadResource is safe to call again (it checks if assets are already loaded).

        KIZUNA.dispos_manager = std::ptr::null();
    }

    // Reset resource/scene state — after scene transitions, ResourceManager may have
    // invalidated cached assets, and Unity destroys scene-scoped objects.
    KIZUNA.resources_loaded = false;
    KIZUNA.all_menu_content = std::ptr::null();

    // Clear the singleton so get_Instance() returns null again
    // (avoids stale state if vanilla photo mode runs later)
    clear_photograph_top_sequence_singleton();

    // Clear locators from old scene
    KIZUNA.locators.clear();
    KIZUNA.locator_index = 0;

    // Destroy the spot root GameObject (and all children including locators + effects)
    if !KIZUNA.spot_root.is_null() {
        gameobject_set_active(KIZUNA.spot_root, false, None);
        KIZUNA.spot_root = std::ptr::null();
    }

    KIZUNA.spot_data = std::ptr::null();
    KIZUNA.photo_ready = false;
    KIZUNA.photo_init_frame = 0;
    KIZUNA.saved_cam_for_preview = None;
    SESSION = crate::state::PhotoModeSession::default();
    KIZUNA_SLOT_SELECTED = false;
    VANILLA_MENU_PENDING = VanillaMenuPending::None;
    KIZUNA.help_visible = true;
    KIZUNA.map_player_visible = false;
    KIZUNA.map_npcs_visible = false;
    KIZUNA_SPOT_NAMES.lock().unwrap().clear();
    KIZUNA_LOADED_SPOTS.lock().unwrap().clear();
    *KIZUNA_PENDING_SPOT_APPLY.lock().unwrap() = None;
    KIZUNA_SCENE_NAMES.lock().unwrap().clear();
    KIZUNA_LOADED_SCENES.lock().unwrap().clear();
    KIZUNA.last_loaded_scene_index = None;
    KIZUNA.hub_sequence = std::ptr::null();
    crate::reset_zone_display();
    crate::look_at::SLOT_HEAD_TRANSFORM = [std::ptr::null(); 8];

    // Free all GC handles — allow managed objects to be collected
    free_all_gc_handles();

    // Note: KIZUNA_STATE is set by the caller (perform_kizuna_exit sets Transition)
    println!("[PhotoMode+] Kizuna photo mode cleaned up");
}

/// Reset kizuna-specific state only (called by reset_all_photo_state on BackToTitle).
/// Does NOT call dispos_manager_end or destroy GOs — those may already be invalid after title return.
pub unsafe fn reset_kizuna_state() {
    KIZUNA.dispos_manager = std::ptr::null();
    KIZUNA.resources_loaded = false;
    KIZUNA.all_menu_content = std::ptr::null();
    KIZUNA.locators.clear();
    KIZUNA.locator_index = 0;
    KIZUNA.spot_root = std::ptr::null();
    KIZUNA.spot_data = std::ptr::null();
    KIZUNA.photo_ready = false;
    KIZUNA.photo_init_frame = 0;
    KIZUNA.saved_cam_for_preview = None;
    KIZUNA_SLOT_SELECTED = false;
    VANILLA_MENU_PENDING = VanillaMenuPending::None;
    KIZUNA.help_visible = true;
    KIZUNA.map_player_visible = false;
    KIZUNA.map_npcs_visible = false;
    KIZUNA_SPOT_NAMES.lock().unwrap().clear();
    KIZUNA_LOADED_SPOTS.lock().unwrap().clear();
    *KIZUNA_PENDING_SPOT_APPLY.lock().unwrap() = None;
    KIZUNA_SCENE_NAMES.lock().unwrap().clear();
    KIZUNA_LOADED_SCENES.lock().unwrap().clear();
    KIZUNA.last_loaded_scene_index = None;
    KIZUNA.hub_sequence = std::ptr::null();
    KIZUNA_STATE = KizunaState::Walking;
    free_all_gc_handles();
}
