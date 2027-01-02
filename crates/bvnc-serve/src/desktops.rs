//! Finds the desktops that run on this Linux machine, for a program that was started outside of them.
use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

/// One that can be shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Desktop {
    /// `wayland-1`, `wayland-1/DP-2` for one of several displays, or `:1`.
    pub id: String,
    pub name: String,
    /// What a program needs in its environment to be there.
    pub env: Vec<(String, String)>,
}

impl Desktop {
    /// The output that is meant, of a desktop with several.
    pub fn output(id: &str) -> Option<&str> {
        id.split_once('/').map(|i| i.1)
    }
}

fn me() -> u32 {
    rustix::process::geteuid().as_raw()
}

fn run_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(|| format!("/run/user/{}", me()).into())
}

fn proc_file(pid: u32, what: &str) -> Vec<String> {
    let all = std::fs::read(format!("/proc/{pid}/{what}")).unwrap_or_default();
    all.split(|b| *b == 0).filter(|p| !p.is_empty()).map(|p| String::from_utf8_lossy(p).into_owned()).collect()
}

/// Wayland's sockets, without what belongs to them. The compositor decides who may connect.
fn wayland() -> Vec<String> {
    let all = std::fs::read_dir(run_dir()).into_iter().flatten().flatten();
    let mut all: Vec<String> = all.filter_map(|f| f.file_name().into_string().ok()).filter(|n| n.strip_prefix("wayland-").is_some_and(|n| n.parse::<u32>().is_ok())).filter(|n| UnixStream::connect(run_dir().join(n)).is_ok()).collect();
    all.sort();
    all
}

/// The server of an X display, if it is up, as its user and its arguments.
fn server(socket: &Path) -> Option<(u32, Vec<String>)> {
    let s = UnixStream::connect(socket).ok()?;
    let who = rustix::net::sockopt::socket_peercred(&s).ok()?;
    Some((who.uid.as_raw(), proc_file(who.pid.as_raw_nonzero().get() as u32, "cmdline")))
}

/// Our programs on each X display, as the key to it that they have.
fn keys() -> HashMap<String, Option<String>> {
    let mut all = HashMap::new();
    for p in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = p.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        if p.metadata().map(|m| m.uid()).ok() != Some(me()) {
            continue;
        }
        let env = proc_file(pid, "environ");
        let var = |k: &str| env.iter().find_map(|v| v.strip_prefix(k)?.strip_prefix('=').map(str::to_owned));
        if let Some(d) = var("DISPLAY") {
            let d = d.split('.').next().unwrap_or_default().to_owned();
            let key = var("XAUTHORITY").filter(|k| Path::new(k).is_file());
            let known = all.entry(d).or_insert(None);
            *known = known.take().or(key);
        }
    }
    all
}

/// Xwayland shows single windows of a Wayland desktop, which is there as itself.
fn rootless(args: &[String]) -> bool {
    args.first().is_some_and(|a| a.ends_with("Xwayland")) && args.iter().any(|a| a == "-rootless")
}

fn x11() -> Vec<Desktop> {
    let mut found: Vec<u32> = std::fs::read_dir("/tmp/.X11-unix").into_iter().flatten().flatten().filter_map(|f| f.file_name().to_str()?.strip_prefix('X')?.parse().ok()).collect();
    found.sort();
    let mut ours = None;
    found.into_iter().filter_map(|n| {
        let (uid, args) = server(Path::new(&format!("/tmp/.X11-unix/X{n}")))?;
        let id = format!(":{n}");
        if rootless(&args) {
            return None;
        }
        let told = args.iter().position(|a| a == "-auth").and_then(|i| args.get(i + 1)).filter(|f| std::fs::File::open(f).is_ok()).cloned();
        let key = told.or_else(|| ours.get_or_insert_with(keys).get(&id).cloned().flatten());
        // Another user's, such as the one that asks who signs in, unless we were given the key.
        if uid != me() && key.is_none() && !ours.get_or_insert_with(keys).contains_key(&id) {
            return None;
        }
        let env = [("DISPLAY".to_owned(), id.clone())].into_iter().chain(key.map(|k| ("XAUTHORITY".to_owned(), k))).collect();
        Some(Desktop { name: format!("Desktop {id}"), id, env })
    }).collect()
}

/// Those that can be shown, Wayland's first. `outputs` asks the one in the environment for its displays.
pub fn desktops(outputs: impl Fn(&Desktop) -> Vec<String>) -> Vec<Desktop> {
    let mut all = vec![];
    for id in wayland() {
        let env = vec![("WAYLAND_DISPLAY".to_owned(), id.clone()), ("XDG_RUNTIME_DIR".to_owned(), run_dir().to_string_lossy().into_owned())];
        let one = Desktop { name: "Desktop".into(), id, env };
        let names = outputs(&one);
        let several = names.len() > 1;
        all.extend(names.into_iter().enumerate().map(|(i, n)| match several {
            true => Desktop { id: if i == 0 { one.id.clone() } else { format!("{}/{n}", one.id) }, name: format!("Desktop {n}"), env: one.env.clone() },
            false => one.clone(),
        }));
    }
    all.extend(x11());
    if let [one] = &mut all[..] {
        one.name = "Desktop".into();
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desktop_s_own_xwayland_is_left_out() {
        let args = |a: &str| a.split(' ').map(str::to_owned).collect::<Vec<_>>();
        assert!(rootless(&args("/usr/bin/Xwayland :0 -rootless -core")));
        assert!(!rootless(&args("Xwayland :5 -geometry 1280x800")));
        assert!(!rootless(&args("/usr/bin/Xtigervnc :1 -rootless")));
        assert_eq!(Desktop::output("wayland-1/DP-2"), Some("DP-2"));
        assert_eq!(Desktop::output(":1"), None);
    }
}
