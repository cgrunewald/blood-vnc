//! The command line, also for a program that has bvnc-serve inside.
use crate::{Options, Result, What};
use std::net::{SocketAddr, TcpListener, ToSocketAddrs};

const HELP: &str = "Shows a display, one window or one app to VNC clients.

usage: bvnc-serve [what]... [options]
  --list               the windows that can be shown, and stop
  --window <title>     one window: its id from --list, or a part of its title
  --app <name>         all windows of an app
  --display            the whole display, as without any of these
  --listen <address>   default 127.0.0.1:5900; with port 0, a free one. The second thing to show gets the next port,
                       and so on
  --password-file <f>  the password is the first line of this file
  --view-only          clients can't type or click
  --rate <n>           pictures per second at most, default 30

on Linux:
  --desktops           the desktops that run here, and stop
  --on <desktop>       one of them; default: the one it was started on, else the first
  --inetd              serve the one client that is connected to the standard input, and end with it

BVNC_PASSWORD in the environment is the password as well. Only its first 8 characters count, and nothing is
encrypted: use a tunnel to reach another machine.";

/// Runs until what is shown is gone. `args` are those after the program's name.
pub fn run(args: impl IntoIterator<Item = String>) -> Result<()> {
    let mut all = vec![];
    let mut o = Options { what: What::Display, output: None, password: std::env::var("BVNC_PASSWORD").ok().filter(|p| !p.is_empty()), view_only: false, rate: 30 };
    let mut listen = "127.0.0.1:5900".to_owned();
    let (mut list, mut desktops, mut inetd, mut on) = (false, false, false, None);
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--list" => list = true,
            "--desktops" => desktops = true,
            "--inetd" => inetd = true,
            "--on" => on = Some(value()?),
            "--window" => all.push(What::Window(value()?)),
            "--app" => all.push(What::App(value()?)),
            "--display" => all.push(What::Display),
            "--listen" => listen = value()?,
            "--password-file" => o.password = Some(std::fs::read_to_string(value()?)?.lines().next().filter(|l| !l.is_empty()).ok_or("the password file is empty")?.to_owned()),
            "--view-only" => o.view_only = true,
            "--rate" => o.rate = value()?.parse()?,
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(());
            }
            _ => return Err(format!("unknown argument {a}; see --help").into()),
        }
    }
    #[cfg(target_os = "linux")]
    {
        if desktops {
            for d in found() {
                println!("{}\t{}", d.id, d.name);
            }
            return Ok(());
        }
        o.output = go(on.as_deref())?;
    }
    #[cfg(not(target_os = "linux"))]
    if desktops || on.is_some() {
        return Err("--desktops and --on are for Linux".into());
    }
    if list {
        for w in crate::list()? {
            println!("{}\t{}\t{}x{}\t{}", w.id, w.app, w.width, w.height, w.title.replace(['\n', '\t'], " "));
        }
        return Ok(());
    }
    if inetd {
        o.what = all.pop().unwrap_or(What::Display);
        return one(o);
    }
    if all.is_empty() {
        all.push(What::Display);
    }
    let first: SocketAddr = listen.to_socket_addrs()?.next().ok_or("no such address")?;
    let mut running = vec![];
    for (i, what) in all.into_iter().enumerate() {
        let port = if first.port() == 0 { 0 } else { first.port().checked_add(i as u16).ok_or("no port is left")? };
        let listener = TcpListener::bind((first.ip(), port))?;
        println!("listening on {}\t{what:?}", listener.local_addr()?);
        let (name, o) = (format!("{what:?}"), Options { what, ..o.clone() });
        running.push((name, std::thread::spawn(move || crate::serve(listener, o))));
    }
    // One may end before the others.
    let mut failed = vec![];
    for (name, r) in running {
        if let Err(e) = r.join().map_err(|_| "it crashed")? {
            failed.push(format!("{name}: {e}"));
        }
    }
    Err(failed.join("\n").into())
}

/// Serves the client on the standard input. Whoever started this learns from `ready` that there is a picture.
#[cfg(unix)]
fn one(o: Options) -> Result<()> {
    use std::io::Write;
    use std::os::fd::AsFd;
    let stream = std::io::stdin().as_fd().try_clone_to_owned()?.into();
    crate::attend(stream, o, || {
        println!("ready");
        _ = std::io::stdout().flush();
    })
}

#[cfg(not(unix))]
fn one(_: Options) -> Result<()> {
    Err("--inetd is not on this system".into())
}

/// The desktops here. Each Wayland one is asked by a copy of this program that is there.
#[cfg(target_os = "linux")]
fn found() -> Vec<crate::desktops::Desktop> {
    if std::env::var_os(ASKED).is_some() {
        // That copy: one line for each display.
        let names = crate::wayland::outputs().unwrap_or_default();
        return names.into_iter().map(|n| crate::desktops::Desktop { id: n, name: String::new(), env: vec![] }).collect();
    }
    crate::desktops::desktops(|d| {
        let out = there(d).env(ASKED, "1").stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output();
        out.map(|o| String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.split('\t').next().map(str::to_owned)).collect()).unwrap_or_default()
    })
}

#[cfg(target_os = "linux")]
const ASKED: &str = "BVNC_OUTPUTS";

/// This program again, with the same arguments, on a desktop.
#[cfg(target_os = "linux")]
fn there(d: &crate::desktops::Desktop) -> std::process::Command {
    use std::os::unix::process::CommandExt;
    let mut c = std::process::Command::new("/proc/self/exe");
    // A program with several names goes by it.
    c.arg0(std::env::args_os().next().unwrap_or_default());
    c.args(std::env::args_os().skip(1)).env_remove("DISPLAY").env_remove("WAYLAND_DISPLAY").envs(d.env.iter().cloned());
    c
}

/// Goes to the desktop that is meant: starts again there, if this isn't it. Returns the display that is meant.
#[cfg(target_os = "linux")]
fn go(on: Option<&str>) -> Result<Option<String>> {
    use std::os::unix::process::CommandExt;
    const WENT: &str = "BVNC_ON";
    if std::env::var_os(WENT).is_some() || (on.is_none() && ["WAYLAND_DISPLAY", "DISPLAY"].iter().any(|v| std::env::var_os(v).is_some())) {
        return Ok(on.and_then(crate::desktops::Desktop::output).map(str::to_owned));
    }
    // There may be many displays, and asking them takes a moment: the one that is named is enough.
    let all = crate::desktops::desktops(|d| match on {
        Some(on) if on.split('/').next() == Some(&d.id) => vec![crate::desktops::Desktop::output(on).unwrap_or_default().to_owned()],
        Some(_) => vec![],
        None => vec![String::new()],
    });
    let Some(d) = all.iter().find(|d| on.is_none_or(|on| on.split('/').next() == Some(&d.id))) else {
        return Err(match on {
            Some(on) => format!("there is no desktop {on} here; see --desktops").into(),
            None => "no desktop runs here".into(),
        });
    };
    Err(there(d).env(WENT, "1").exec().into())
}
