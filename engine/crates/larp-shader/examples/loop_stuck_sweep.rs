//! A digest and the validator's word for each of the title's programs on a Radeon:
//! `loop_stuck_sweep <created-shaders.bin> <out> <emulated: 0|1>`, once with `LARP_LOOP_STUCK=0`
//! and once without, then compare the two lists.
use larp_shader::emit;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let all = std::fs::read(&args[0]).expect("read");
    let emulated = args[2] == "1";
    emit::set_host_amd(true);
    emit::set_host_wave_range(32, 64);
    emit::set_mesh_emulation(emulated);
    emit::set_amd_no_mesh(emulated);
    emit::set_translator_facts(emit::TranslatorFacts { join_edges: true, loop_exit: true, loop_tails: true, ..Default::default() });
    let mut programs = Vec::new();
    let mut at = 8;
    while at + 4 <= all.len() {
        let len = u32::from_le_bytes(all[at..at + 4].try_into().unwrap()) as usize;
        let Some(c) = all.get(at + 4..at + 4 + len) else { break };
        programs.push(c);
        at += 4 + len;
    }
    // Only the programs named, if any are.
    let only = &args[3..];
    programs.retain(|c| only.is_empty() || only.iter().any(|n| blake3::hash(c).to_hex().starts_with(n.as_str())));
    let next = AtomicUsize::new(0);
    let lines = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get().saturating_sub(6).max(2)) {
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, || {
                let mut validator = emit::validator::Validator::load(emit::validator::Validator::default_path().as_deref()).expect("a validator");
                while let Some(c) = programs.get(next.fetch_add(1, Relaxed)) {
                    let name = blake3::hash(c).to_hex()[..16].to_owned();
                    let Ok(made) = std::panic::catch_unwind(|| emit::translate(c)) else {
                        println!("PANIC {name} {:?}", emit::translation_stage(c).ok());
                        lines.lock().unwrap().push(format!("{name} PANIC"));
                        continue;
                    };
                    let said = match made {
                        Ok(mut shader) => {
                            let digest = blake3::hash(&shader.dxil).to_hex()[..16].to_owned();
                            match validator.validate(&mut shader.dxil) {
                                Ok(_) => format!("{digest} valid"),
                                Err(e) => format!("{digest} NOT VALID {}", e.to_string().lines().next().unwrap_or_default()),
                            }
                        }
                        Err(e) => format!("- refused {}", e.to_string().lines().next().unwrap_or_default()),
                    };
                    lines.lock().unwrap().push(format!("{name} {:?} {said}", emit::translation_stage(c).ok()));
                }
            }).unwrap();
        }
    });
    let mut lines = lines.into_inner().unwrap();
    lines.sort();
    std::fs::write(&args[1], lines.join("\n")).expect("write");
    println!("{} programs", lines.len());
}
