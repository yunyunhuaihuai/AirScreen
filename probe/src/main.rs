// Shared modules also contain production-only actions not used by this probe.
#![allow(dead_code)]
#[path = "../../src-tauri/src/display.rs"]
mod display;
#[path = "../../src-tauri/src/dpi.rs"]
mod dpi;
#[path = "../../src-tauri/src/topology.rs"]
mod topology;
use topology::{apply, Change::*};
fn summary(g: &display::Graph) {
    for s in &g.screens {
        println!(
            "{} {}x{} @{} {}% {},{} {}",
            s.name, s.width, s.height, s.hz, s.scale, s.x, s.y, s.rotation
        )
    }
    println!("mode={}", g.layout().mode)
}
fn main() {
    let g = display::query().unwrap();
    let arg = std::env::args().nth(1).unwrap_or_default();
    if arg.is_empty() {
        println!("{}", serde_json::to_string_pretty(&g.layout()).unwrap());
        return;
    }
    let Some(v) = g.layout().mobile else {
        eprintln!("未检测到活跃 SudoVDA，未执行任何调整");
        return;
    };
    let s = &g.screens[v];
    summary(&g);
    let test = match arg.as_str() {
        "validate" => {
            for c in [Move(s.x + 16, s.y), Rotate, Clone(true)] {
                println!("{c:?} {:?}", apply(&g, c, true))
            }
            return;
        }
        "scale" => Scale(if s.scale == 175 { 150 } else { 175 }),
        "move" => Move(s.x + 16, s.y),
        "rotate" => Rotate,
        "mirror" => Clone(true),
        _ => return,
    };
    if g.layout().mode != "extend" {
        eprintln!("仅在独立扩展状态下测试");
        return;
    }
    let result = apply(&g, test, false);
    println!("test {test:?} {result:?}");
    let now = display::query().unwrap();
    summary(&now);
    if result.is_ok() {
        std::thread::sleep(std::time::Duration::from_millis(750));
        let r = match test {
            Scale(_) => apply(&now, Scale(s.scale), false),
            Move(..) => apply(&now, Move(s.x, s.y), false),
            Clone(_) => apply(&now, Clone(false), false),
            _ => topology::restore(&g),
        };
        println!("restore {r:?}");
    }
    std::thread::sleep(std::time::Duration::from_millis(650));
    let a = display::query().unwrap();
    summary(&a);
    if a.layout() != g.layout() && !matches!(test, Scale(_)) {
        println!("restore snapshot {:?}", topology::restore(&g));
        std::thread::sleep(std::time::Duration::from_millis(600));
        summary(&display::query().unwrap());
    }
}
