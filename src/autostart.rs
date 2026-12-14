//! Start with Windows: the `kitje` value under `HKCU\…\Run`.
//!
//! The value holds the exe's full path. When the zip version is moved, kitje fixes the path
//! the next time it starts; it never adds the value on its own (issue #18).

/// What the Run value should say for `exe`.
pub fn run_value(exe: &str) -> String {
    format!("\"{exe}\"")
}

/// The new Run value when the current one points somewhere else, or None to leave it.
/// `current` is None when there is no value: kitje doesn't add one. A test instance
/// (`KITJE_HOME` set) never touches the real one.
pub fn corrected(current: Option<&str>, exe: &str, test_instance: bool) -> Option<String> {
    let current = current?;
    if test_instance {
        return None;
    }
    let target = current.trim().trim_matches('"');
    (!target.eq_ignore_ascii_case(exe)).then(|| run_value(exe))
}

/// At startup: point an existing Run value at this exe.
pub fn fix_path() {
    let Ok(exe) = std::env::current_exe() else { return };
    let exe = exe.to_string_lossy();
    let test_instance = std::env::var_os("KITJE_HOME").is_some();
    if let Some(value) = corrected(crate::win::autostart_value().as_deref(), &exe, test_instance) {
        crate::win::write_autostart(&value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"D:\Tools\kitje\kitje.exe";

    #[test]
    fn moved_exe_gets_the_new_path() {
        assert_eq!(corrected(Some(r#""C:\Old\kitje.exe""#), EXE, false), Some(format!("\"{EXE}\"")));
    }

    #[test]
    fn same_path_is_left_alone() {
        assert_eq!(corrected(Some(r#""D:\Tools\kitje\kitje.exe""#), EXE, false), None);
        assert_eq!(corrected(Some(r#""d:\tools\KITJE\kitje.exe""#), EXE, false), None);
        assert_eq!(corrected(Some(r"D:\Tools\kitje\kitje.exe"), EXE, false), None);
    }

    #[test]
    fn never_adds_a_value() {
        assert_eq!(corrected(None, EXE, false), None);
    }

    #[test]
    fn test_instance_leaves_the_real_value() {
        assert_eq!(corrected(Some(r#""C:\Old\kitje.exe""#), EXE, true), None);
    }
}
