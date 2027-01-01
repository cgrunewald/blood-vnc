//! The native harness of ../CONTRACT.md for blood-vnc: bench-blood HOST PORT
use blood_vnc::{Connection, Event, Options};
use std::time::Instant;

#[repr(C)]
struct Timespec { sec: i64, nsec: i64 }
unsafe extern "C" { fn clock_gettime(clock: i32, t: *mut Timespec) -> i32; }

/// User and system time of all threads.
fn cpu() -> f64 {
    let mut t = Timespec { sec: 0, nsec: 0 };
    unsafe { clock_gettime(2, &mut t) };
    t.sec as f64 * 1e3 + t.nsec as f64 / 1e6
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut vnc = Connection::open(format!("{}:{}", a[1], a[2]), Options::default()).unwrap();
    let mut start = (Instant::now(), cpu());
    let mut updates = 0;
    loop {
        for e in vnc.wait().unwrap() {
            match e {
                Event::Connected { .. } => start = (Instant::now(), cpu()),
                Event::Frame => { updates += 1; vnc.client.take_damage(); }
                Event::Bell => {
                    let (wall, cpu) = (start.0.elapsed().as_secs_f64() * 1e3, cpu() - start.1);
                    let (w, h) = vnc.client.size();
                    let mut hash = 0xcbf29ce484222325u64;
                    for p in vnc.client.pixels().chunks_exact(4) {
                        hash = (hash ^ u32::from_le_bytes([p[0], p[1], p[2], 0]) as u64).wrapping_mul(0x100000001b3);
                    }
                    println!("{{\"lib\":\"blood-vnc\",\"version\":\"0.1.0\",\"updates\":{updates},\"wall_ms\":{wall:.3},\"cpu_ms\":{cpu:.3},\"width\":{w},\"height\":{h},\"hash\":\"{hash:016x}\"}}");
                    return;
                }
                Event::Failed(why) => panic!("{why}"),
                _ => {}
            }
        }
    }
}
