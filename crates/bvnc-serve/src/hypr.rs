//! Asks Hyprland where its windows are, over its own socket.
use crate::{Result, Window};
use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

pub struct Hypr(PathBuf);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Client {
    pub address: u64,
    /// The name that Wayland's list of windows has for it.
    pub id: String,
    pub app: String,
    pub title: String,
    pub at: (i32, i32),
    pub size: (i32, i32),
    pub workspace: i64,
}

impl Client {
    pub fn window(&self) -> Window {
        Window { id: self.id.clone(), app: self.app.clone(), title: self.title.clone(), width: self.size.0.max(0) as u32, height: self.size.1.max(0) as u32 }
    }

    pub fn holds(&self, x: i32, y: i32) -> bool {
        (self.at.0..self.at.0 + self.size.0).contains(&x) && (self.at.1..self.at.1 + self.size.1).contains(&y)
    }
}

fn address(v: &Value) -> Option<u64> {
    u64::from_str_radix(v["address"].as_str()?.strip_prefix("0x")?, 16).ok()
}

fn read(all: &Value) -> Vec<Client> {
    let pair = |v: &Value| Some((v[0].as_i64()? as i32, v[1].as_i64()? as i32));
    let mut all: Vec<(i64, Client)> = all.as_array().into_iter().flatten().filter(|c| c["mapped"] != false && c["hidden"] != true).filter_map(|c| {
        let text = |k: &str| c[k].as_str().unwrap_or_default().to_owned();
        let client = Client { address: address(c)?, id: c["stableId"].as_str()?.to_owned(), app: text("class"), title: text("title"), at: pair(&c["at"])?, size: pair(&c["size"])?, workspace: c["workspace"]["id"].as_i64().unwrap_or(0) };
        Some((c["focusHistoryID"].as_i64().unwrap_or(i64::MAX), client))
    }).collect();
    all.sort_by_key(|c| c.0);
    all.into_iter().map(|c| c.1).collect()
}

impl Hypr {
    /// The one whose Wayland socket we use.
    pub fn find() -> Option<Hypr> {
        let run = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
        let display = std::env::var("WAYLAND_DISPLAY").ok()?;
        // hyprland.lock has its process and its socket's name.
        std::fs::read_dir(run.join("hypr")).ok()?.flatten().map(|d| d.path()).find_map(|d| {
            let lock = std::fs::read_to_string(d.join("hyprland.lock")).ok()?;
            let same = lock.lines().nth(1).is_some_and(|l| l.trim() == display.rsplit('/').next().unwrap_or_default());
            let h = Hypr(d.join(".socket.sock"));
            (same && h.ask("version").is_ok()).then_some(h)
        })
    }

    fn ask(&self, what: &str) -> Result<String> {
        let mut s = UnixStream::connect(&self.0)?;
        s.set_read_timeout(Some(Duration::from_secs(2)))?;
        s.write_all(what.as_bytes())?;
        let mut all = String::new();
        s.read_to_string(&mut all)?;
        Ok(all)
    }

    /// Windows, the one used last first.
    pub fn clients(&self) -> Result<Vec<Client>> {
        Ok(read(&serde_json::from_str(&self.ask("j/clients")?)?))
    }

    /// The window that gets keys.
    pub fn active(&self) -> Option<u64> {
        address(&serde_json::from_str(&self.ask("j/activewindow").ok()?).ok()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_as_hyprland_tells_them() {
        let one = |id: &str, last: i64, hidden: bool| serde_json::json!({"address": "0x1f", "stableId": id, "class": "kitty", "title": "a", "at": [10, -5], "size": [300, 200], "workspace": {"id": 2, "name": "2"}, "focusHistoryID": last, "mapped": true, "hidden": hidden});
        let all = read(&serde_json::json!([one("a", 1, false), one("b", 0, false), one("c", 2, true)]));
        assert_eq!(all.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["b", "a"]);
        assert_eq!((all[0].address, all[0].workspace), (31, 2));
        assert!(all[0].holds(10, -5) && all[0].holds(309, 194) && !all[0].holds(310, 0));
    }
}
