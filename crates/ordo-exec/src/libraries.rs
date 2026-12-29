//! Libraries by name come from the system folder only (D190). portable-pty 0.9.0 loads `conpty.dll`
//! by its bare name before it uses the one of Windows (`src/win/psuedocon.rs`, `load_conpty`), so one
//! in the current folder, or in a folder of PATH, would run inside the operator client.
//!
//! The `unsafe` call (D20) is `SetDefaultDllDirectories`, declared by hand.

#![allow(unsafe_code)]

use std::io;
use std::sync::OnceLock;

/// `LOAD_LIBRARY_SEARCH_SYSTEM32`.
const SYSTEM: u32 = 0x0000_0800;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetDefaultDllDirectories(flags: u32) -> i32;
}

/// Limits every later load of a library by name, in this process, to the system folder. It is
/// called before the first pseudo-terminal; the error is the operating system's code.
pub(crate) fn system_only() -> io::Result<()> {
    static DONE: OnceLock<Result<(), i32>> = OnceLock::new();
    let done = DONE.get_or_init(|| {
        // SAFETY: the function takes a number and no pointer; it changes only where this process
        // looks for libraries that it loads later.
        match unsafe { SetDefaultDllDirectories(SYSTEM) } {
            0 => Err(io::Error::last_os_error()
                .raw_os_error()
                .unwrap_or_default()),
            _ => Ok(()),
        }
    });
    done.map_err(io::Error::from_raw_os_error)
}

#[cfg(test)]
mod tests {
    use std::ffi::c_void;
    use std::process::Command;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn FreeLibrary(library: *mut c_void) -> i32;
    }

    const CHILD: &str = "ORDO_TEST_LIBRARIES_CHILD";

    /// Whether `conpty.dll` is loaded by its name, as portable-pty does it.
    fn loads() -> bool {
        let name: Vec<u16> = "conpty.dll\0".encode_utf16().collect();
        // SAFETY: the name ends with a zero and lives longer than the call; what was loaded is given
        // back once.
        unsafe {
            let library = LoadLibraryW(name.as_ptr());
            !library.is_null() && FreeLibrary(library) != 0
        }
    }

    /// The child: a library of that name is in its current folder.
    #[test]
    fn a_library_in_the_current_folder_is_not_loaded_by_name_d190() {
        if std::env::var_os(CHILD).is_some() {
            assert!(loads(), "without the call it is loaded");
            super::system_only().unwrap_or_else(|e| panic!("{e}"));
            assert!(!loads(), "it is still loaded");
            return;
        }
        let dir = std::env::temp_dir().join(format!("ordo-libraries-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        // A library of Windows that does nothing when it is loaded, under the other name.
        let root = std::env::var("SystemRoot").unwrap_or_else(|e| panic!("{e}"));
        std::fs::copy(
            format!(r"{root}\System32\version.dll"),
            dir.join("conpty.dll"),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let me = std::env::current_exe().unwrap_or_else(|e| panic!("{e}"));
        let test = "libraries::tests::a_library_in_the_current_folder_is_not_loaded_by_name_d190";
        let ran = Command::new(me)
            .args(["--exact", test])
            .env(CHILD, "1")
            .current_dir(&dir)
            .output()
            .unwrap_or_else(|e| panic!("{e}"));
        let _ = std::fs::remove_dir_all(&dir);
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(ran.status.success(), "{said}");
        assert!(said.contains("1 passed"), "{said}");
    }
}
