use js_sys::{Object, Reflect, Uint8Array};
use wasm_bindgen::{JsCast, JsValue};

use super::browser::FileEntry;

fn mounted_files() -> Option<JsValue> {
    let window = web_sys::window()?;
    return Reflect::get(window.as_ref(), &JsValue::from_str("__octamedicVirtualFiles")).ok();
}

pub fn list_files(directory: &str) -> Vec<FileEntry> {
    let Some(files) = mounted_files() else {
        return Vec::new();
    };
    let prefix = format!("{directory}/");
    let mut entries: Vec<FileEntry> = Object::keys(files.unchecked_ref::<Object>())
        .iter()
        .filter_map(|key| {
            let key = key.as_string()?;
            let name = key.strip_prefix(&prefix)?;
            if name.is_empty() || name.contains('/') {
                return None;
            }
            let bytes = Reflect::get(&files, &JsValue::from_str(&key)).ok()?;
            let size = Reflect::get(&bytes, &JsValue::from_str("byteLength"))
                .ok()?
                .as_f64()? as u64;
            return Some(FileEntry {
                name: name.to_owned(),
                bytes: size,
            });
        })
        .collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    return entries;
}

pub fn file_bytes(directory: &str, name: &str) -> Option<Vec<u8>> {
    let files = mounted_files()?;
    let value = Reflect::get(&files, &JsValue::from_str(&format!("{directory}/{name}"))).ok()?;
    if value.is_undefined() {
        return None;
    }
    return Some(Uint8Array::new(&value).to_vec());
}

fn host_call(name: &str, args: &js_sys::Array) -> Result<JsValue, String> {
    let window = web_sys::window().ok_or("Browser unavailable")?;
    let host = Reflect::get(window.as_ref(), &JsValue::from_str("octamedicFS"))
        .map_err(|_| "Filesystem unavailable")?;
    let function = Reflect::get(&host, &JsValue::from_str(name))
        .map_err(|_| "Filesystem unavailable")?
        .dyn_into::<js_sys::Function>()
        .map_err(|_| "Filesystem unavailable")?;
    return function.apply(&host, args).map_err(|_| "Filesystem operation failed".to_owned());
}

// Writes return a ticket. The host reports completion after storage commits.
pub fn write_file(path: &str, bytes: &[u8]) -> Result<u32, String> {
    let args = js_sys::Array::new();
    args.push(&JsValue::from_str(path));
    args.push(&Uint8Array::from(bytes));
    return host_call("write", &args)?.as_f64().map(|id| id as u32)
        .ok_or_else(|| "Can't save it".to_owned());
}

pub fn take_result(ticket: u32) -> Option<Result<(), String>> {
    let args = js_sys::Array::new();
    args.push(&JsValue::from_f64(ticket as f64));
    let value = host_call("takeResult", &args).unwrap_or_else(|error| JsValue::from_str(&error));
    let message = value.as_string()?;
    return Some(if message.is_empty() { Ok(()) } else { Err(message) });
}

pub fn delete_file(path: &str) -> Result<u32, String> {
    let args = js_sys::Array::new();
    args.push(&JsValue::from_str(path));
    return host_call("remove", &args)?.as_f64().map(|id| id as u32)
        .ok_or_else(|| "Can't delete it".to_owned());
}
