use bvnc_serve::{Options, Result, What};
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

BVNC_PASSWORD in the environment is the password as well. Only its first 8 characters count, and nothing is
encrypted: use a tunnel to reach another machine.";

fn main() {
    if let Err(e) = start() {
        eprintln!("bvnc-serve: {e}");
        std::process::exit(1);
    }
}

fn start() -> Result<()> {
    let mut all = vec![];
    let mut o = Options { what: What::Display, password: std::env::var("BVNC_PASSWORD").ok().filter(|p| !p.is_empty()), view_only: false, rate: 30 };
    let mut listen = "127.0.0.1:5900".to_owned();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--list" => {
                for w in bvnc_serve::list()? {
                    println!("{}\t{}\t{}x{}\t{}", w.id, w.app, w.width, w.height, w.title);
                }
                return Ok(());
            }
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
        running.push((name, std::thread::spawn(move || bvnc_serve::serve(listener, o))));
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
