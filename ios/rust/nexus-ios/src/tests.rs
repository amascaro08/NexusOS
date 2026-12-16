//! Host-side tests: the C ABI driven the way the Swift app drives it, on Linux.

use super::*;
use std::collections::HashMap;
use std::sync::Mutex as StdMutex;

#[derive(Default)]
struct Recorder {
    events: StdMutex<Vec<Value>>,
    keychain: StdMutex<HashMap<String, String>>,
}

unsafe extern "C" fn on_event(ctx: *mut c_void, json: *const c_char) {
    let rec = unsafe { &*(ctx as *const Recorder) };
    let text = unsafe { CStr::from_ptr(json) }.to_string_lossy();
    rec.events
        .lock()
        .unwrap()
        .push(serde_json::from_str(&text).unwrap());
}

unsafe extern "C" fn kc_read(ctx: *mut c_void, key: *const c_char) -> *mut c_char {
    let rec = unsafe { &*(ctx as *const Recorder) };
    let key = unsafe { CStr::from_ptr(key) }
        .to_string_lossy()
        .into_owned();
    match rec.keychain.lock().unwrap().get(&key) {
        Some(v) => unsafe { libc::strdup(CString::new(v.as_str()).unwrap().as_ptr()) },
        None => std::ptr::null_mut(),
    }
}

unsafe extern "C" fn kc_write(ctx: *mut c_void, key: *const c_char, value: *const c_char) -> bool {
    let rec = unsafe { &*(ctx as *const Recorder) };
    let key = unsafe { CStr::from_ptr(key) }
        .to_string_lossy()
        .into_owned();
    let value = unsafe { CStr::from_ptr(value) }
        .to_string_lossy()
        .into_owned();
    rec.keychain.lock().unwrap().insert(key, value);
    true
}

unsafe extern "C" fn kc_remove(ctx: *mut c_void, key: *const c_char) -> bool {
    let rec = unsafe { &*(ctx as *const Recorder) };
    let key = unsafe { CStr::from_ptr(key) }
        .to_string_lossy()
        .into_owned();
    rec.keychain.lock().unwrap().remove(&key);
    true
}

fn callbacks(rec: &Recorder) -> NexusCallbacks {
    NexusCallbacks {
        context: rec as *const Recorder as *mut c_void,
        on_event: Some(on_event),
        on_video: None,
        keychain_read: Some(kc_read),
        keychain_write: Some(kc_write),
        keychain_remove: Some(kc_remove),
    }
}

fn wait_for(rec: &Recorder, kind: &str) -> Value {
    for _ in 0..200 {
        if let Some(e) = rec
            .events
            .lock()
            .unwrap()
            .iter()
            .find(|e| e["type"] == kind)
        {
            return e.clone();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("no {kind} event: {:?}", rec.events.lock().unwrap());
}

#[test]
fn restore_without_a_stored_session_reports_signed_out_and_reports_status() {
    let rec = Recorder::default();
    let cbs = callbacks(&rec);
    let core = unsafe { nexus_core_new(c"{\"locale\":\"en-GB\"}".as_ptr(), &cbs) };
    assert!(!core.is_null());
    unsafe { nexus_core_command(core, c"{\"cmd\":\"restore\"}".as_ptr()) };
    assert_eq!(wait_for(&rec, "signedOut")["reason"], "none");
    // The host loop reports the idle stream state once.
    assert_eq!(wait_for(&rec, "stream")["active"], false);
    // Unknown commands are reported, never fatal.
    unsafe { nexus_core_command(core, c"{\"cmd\":\"bogus\"}".as_ptr()) };
    assert_eq!(wait_for(&rec, "error")["context"], "command");
    // Settings and a console list without credentials are harmless.
    unsafe {
        nexus_core_command(
            core,
            c"{\"cmd\":\"settings\",\"resolution\":\"p720\",\"bitrateKbps\":30000}".as_ptr(),
        );
        nexus_core_command(core, c"{\"cmd\":\"consoles\"}".as_ptr());
    }
    assert_eq!(wait_for(&rec, "consoles")["items"], json!([]));
    unsafe { nexus_core_free(core) };
}

#[test]
fn keychain_backend_round_trips_through_the_host() {
    let rec = Recorder::default();
    let kc = Keychain(Host(callbacks(&rec)));
    assert_eq!(kc.read("missing").unwrap(), "");
    kc.write("k", "secret value").unwrap();
    assert_eq!(kc.read("k").unwrap(), "secret value");
    kc.remove("k").unwrap();
    assert_eq!(kc.read("k").unwrap(), "");
}

#[test]
fn gamepad_frames_flip_y_and_clamp() {
    let f = gamepad_frame(0, 0x0010 | 1, [0.5, 1.0, -2.0, f32::NAN], [1.5, -0.2]);
    assert_eq!(f.buttons.0, 0x0010, "bit 0 is not a button");
    assert_eq!(f.left_thumb, Vec2::new(0.5, -1.0));
    assert_eq!(f.right_thumb, Vec2::new(-1.0, 0.0));
    assert_eq!(f.triggers, Vec2::new(1.0, 0.0));
}

#[test]
fn null_arguments_are_ignored() {
    unsafe {
        assert!(nexus_core_new(std::ptr::null(), std::ptr::null()).is_null());
        nexus_core_command(std::ptr::null_mut(), std::ptr::null());
        nexus_core_gamepad(std::ptr::null_mut(), 0, 0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        nexus_core_free(std::ptr::null_mut());
    }
    let v = unsafe { CStr::from_ptr(nexus_core_version()) };
    assert_eq!(v.to_str().unwrap(), env!("CARGO_PKG_VERSION"));
}

#[test]
fn library_lists_recent_games_first_then_alphabetically() {
    use nexus_proto::models::{XCloudTitleDTO, XCloudTitlesResponse};
    let dto = |id: &str, name: &str, owned: bool| XCloudTitleDTO {
        title_id: id.into(),
        product_id: format!("P{id}"),
        name: name.into(),
        has_entitlement: owned,
        supported_input_types: vec![],
        supported_tabs: String::new(),
    };
    let titles = XCloudTitlesResponse {
        results: vec![
            dto("1", "zeta", true),
            dto("2", "Alpha", true),
            dto("3", "Mid", true),
            dto("4", "Locked", false),
        ],
    };
    let mru = XCloudTitlesResponse {
        results: vec![dto("3", "Mid", true), dto("1", "zeta", true)],
    };
    let items = crate::xbox::library_items(&titles, Some(&mru), true);
    let order: Vec<&str> = items.iter().map(|i| i.title_id.as_str()).collect();
    assert_eq!(order, ["3", "1", "2"]);
    assert!(items[0].is_in_mru && items[1].is_in_mru && !items[2].is_in_mru);

    let all = crate::xbox::library_items(&titles, None, false);
    assert_eq!(all.len(), 4);
    assert_eq!(all[0].name, "Alpha");
}

#[test]
fn store_logo_is_the_widest_logo_image() {
    let value = serde_json::json!({ "Products": [{ "LocalizedProperties": [{ "Images": [
        { "ImagePurpose": "Poster", "Uri": "//store-images.s-microsoft.com/poster", "Width": 1000 },
        { "ImagePurpose": "Logo", "Uri": "//store-images.s-microsoft.com/small", "Width": 300 },
        { "ImagePurpose": "Logo", "Uri": "//store-images.s-microsoft.com/big", "Width": 1200 },
    ]}]}]});
    assert_eq!(
        crate::xbox::pick_logo(&value),
        "https://store-images.s-microsoft.com/big"
    );
    assert_eq!(crate::xbox::pick_logo(&serde_json::json!({})), "");
}

#[test]
fn network_check_uses_median_and_neighbour_jitter() {
    let (rtt, jitter) = crate::rtt_and_jitter(&[30.0, 50.0, 40.0, 42.0]);
    assert_eq!(rtt, 42.0);
    assert!((jitter - (20.0 + 10.0 + 2.0) / 3.0).abs() < 1e-9);
    assert_eq!(crate::rtt_and_jitter(&[]), (0.0, 0.0));
}

#[test]
fn store_details_pick_art_by_purpose() {
    let v: Value = serde_json::from_str(
        r#"{"Products":[{"ProductId":"9GTA","Properties":{"Category":"Action & adventure"},
          "LocalizedProperties":[{"ProductTitle":"Big City Game","PublisherName":"Studio",
            "Images":[
              {"ImagePurpose":"Poster","Width":720,"Uri":"//img/poster-small"},
              {"ImagePurpose":"Poster","Width":1440,"Uri":"//img/poster"},
              {"ImagePurpose":"TitledHeroArt","Width":1920,"Uri":"https://img/titled"},
              {"ImagePurpose":"Logo","Width":300,"Uri":"//img/logo"}]}]}]}"#,
    )
    .unwrap();
    let d = crate::xbox::store_details(&v);
    let g = &d["9GTA"];
    assert_eq!(g["name"], "Big City Game");
    assert_eq!(g["poster"], "https://img/poster");
    // No SuperHeroArt: the hero falls back to the titled art.
    assert_eq!(g["hero"], "https://img/titled");
    assert_eq!(g["logo"], "https://img/logo");
    assert_eq!(g["categories"][0], "Action & adventure");
}
