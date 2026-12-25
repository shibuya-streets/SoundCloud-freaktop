//! Is the pc doing something heavy right now? (game, render, etc.)
use std::time::Duration;

const LIMIT: f32 = 35.0;

pub fn busy() -> bool {
    let mut system = sysinfo::System::new();
    system.refresh_cpu_usage();
    let nvml = nvml_wrapper::Nvml::init().ok();
    let gpu_load = || {
        nvml.as_ref()
            .and_then(|n| n.device_by_index(0).ok()?.utilization_rates().ok())
            .map_or(0, |u| u.gpu)
    };
    let mut gpu = 0;
    for _ in 0..4 {
        std::thread::sleep(Duration::from_millis(500));
        gpu += gpu_load();
    }
    system.refresh_cpu_usage();
    system.global_cpu_usage() > LIMIT || gpu as f32 / 4.0 > LIMIT
}
