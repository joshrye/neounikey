//! Per-application On/Off mode state (`uk_process_state.txt`).
//!
//! Format recovered from `sub_140026000` / `sub_140026D20`:
//! `<UPPERCASE_EXE_BASENAME>: <0|1>`

use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct ProcessStateStore {
    by_exe: BTreeMap<String, bool>,
    by_pid: BTreeMap<u32, (String, bool)>,
}

impl ProcessStateStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn load(&mut self, path: &Path) {
        self.by_exe.clear();
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        for line in text.lines() {
            let line = line.trim();
            if let Some((exe, val)) = line.rsplit_once(':') {
                let exe = exe.trim().to_ascii_uppercase();
                let val = val.trim();
                if !exe.is_empty() && (val == "0" || val == "1") {
                    self.by_exe.insert(exe, val == "1");
                }
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut out = String::new();
        for (exe, &enabled) in &self.by_exe {
            out.push_str(exe);
            out.push_str(": ");
            out.push(if enabled { '1' } else { '0' });
            out.push('\n');
        }
        std::fs::write(path, out).map_err(|e| format!("Failed to save process state: {e}"))
    }

    pub fn get_for_pid(&self, pid: u32, exe_name: &str) -> Option<bool> {
        if let Some((_, enabled)) = self.by_pid.get(&pid) {
            return Some(*enabled);
        }
        self.by_exe.get(&exe_name.to_ascii_uppercase()).copied()
    }

    pub fn set_for_pid(&mut self, pid: u32, exe_name: &str, enabled: bool) {
        let upper = exe_name.to_ascii_uppercase();
        if !upper.is_empty() {
            self.by_exe.insert(upper.clone(), enabled);
        }
        if pid != 0 {
            self.by_pid.insert(pid, (upper, enabled));
        }
    }
}
