//! Ambient population controls from VODKA's #2563 port, bound to the
//! same title build. Store digests of the checked function entries and let
//! the existing loader build the trampolines from the live image.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use anyhow::{Context, Result, bail, ensure};
use larp_loader::LoadedImage;

const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const CROWD: &str = "LARP_CROWD_DENSITY";
const TRAFFIC: &str = "LARP_TRAFFIC_DENSITY";

static ORIGINAL_PED_CAPACITY: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_PED_AMBIENT: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_PED_SCENARIO: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_ROAD: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_PARKED: AtomicUsize = AtomicUsize::new(0);
static CAPACITY: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());
static PEDESTRIANS: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());
static VEHICLES: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());

macro_rules! population_multiplier {
    ($name:ident, $original:ident, $scale:ident) => {
        #[unsafe(naked)]
        extern "C" fn $name() -> f32 {
            // Keep the incoming argument registers and Windows x64 stack
            // alignment through the call. Scale the returned scalar.
            core::arch::naked_asm!(
                "pushfq",
                "sub rsp, 0x20",
                "call qword ptr [rip + {original}]",
                "vmulss xmm0, xmm0, dword ptr [rip + {scale}]",
                "add rsp, 0x20",
                "popfq",
                "ret",
                original = sym $original,
                scale = sym $scale,
            );
        }
    };
}

population_multiplier!(ped_capacity, ORIGINAL_PED_CAPACITY, CAPACITY);
population_multiplier!(ped_ambient, ORIGINAL_PED_AMBIENT, PEDESTRIANS);
population_multiplier!(ped_scenario, ORIGINAL_PED_SCENARIO, PEDESTRIANS);
population_multiplier!(road_traffic, ORIGINAL_ROAD, VEHICLES);
population_multiplier!(parked_traffic, ORIGINAL_PARKED, VEHICLES);

struct Site {
    name: &'static str,
    rva: u32,
    len: u32,
    sha256: [u8; 32],
    rip_relative: &'static [usize],
    replacement: extern "C" fn() -> f32,
    original: &'static AtomicUsize,
}

static SITES: [Site; 5] = [
    Site {
        name: "pedestrian capacity",
        rva: 0x4_0580,
        len: 10,
        sha256: [
            0x9f, 0x96, 0xe0, 0x64, 0x90, 0x21, 0x80, 0x78, 0x87, 0x39, 0xbc, 0x2b, 0xc1, 0xa9, 0x34, 0xb8,
            0xc5, 0x1e, 0x2b, 0x16, 0x42, 0x04, 0x3a, 0x04, 0x3e, 0x14, 0x2d, 0x60, 0x08, 0x2e, 0x34, 0x9c,
        ],
        rip_relative: &[],
        replacement: ped_capacity,
        original: &ORIGINAL_PED_CAPACITY,
    },
    Site {
        name: "ambient pedestrians",
        rva: 0x4ED_4F00,
        len: 8,
        sha256: [
            0x32, 0x19, 0x79, 0x99, 0x69, 0x0f, 0x0d, 0x71, 0x73, 0x1a, 0x53, 0x59, 0x6e, 0x76, 0x58, 0x5d,
            0x52, 0xf2, 0x2f, 0x94, 0x7b, 0xe8, 0xcd, 0xc8, 0xfd, 0x82, 0x22, 0xdd, 0x57, 0xb5, 0x3c, 0x5f,
        ],
        rip_relative: &[4],
        replacement: ped_ambient,
        original: &ORIGINAL_PED_AMBIENT,
    },
    Site {
        name: "scenario pedestrians",
        rva: 0xE_9F40,
        len: 8,
        sha256: [
            0x3e, 0xe6, 0x33, 0x2a, 0xb0, 0x5d, 0x47, 0x20, 0x29, 0x13, 0x91, 0xa7, 0x71, 0x73, 0x5c, 0x09,
            0x50, 0x67, 0xd2, 0x8a, 0x74, 0x7f, 0x71, 0x83, 0x2b, 0xb1, 0x14, 0xe6, 0x28, 0x42, 0xd6, 0x25,
        ],
        rip_relative: &[4],
        replacement: ped_scenario,
        original: &ORIGINAL_PED_SCENARIO,
    },
    Site {
        name: "road traffic",
        rva: 0x513_F300,
        len: 8,
        sha256: [
            0xc6, 0x9e, 0x76, 0x14, 0xb8, 0xd1, 0x7b, 0x90, 0xb4, 0x34, 0x39, 0x4c, 0xe0, 0x68, 0xf5, 0x9e,
            0xca, 0xea, 0x8d, 0xd3, 0xa2, 0x3a, 0x9d, 0xd6, 0x4c, 0xe0, 0x4b, 0x22, 0xc9, 0xe0, 0xf6, 0x61,
        ],
        rip_relative: &[4],
        replacement: road_traffic,
        original: &ORIGINAL_ROAD,
    },
    Site {
        name: "parked traffic",
        rva: 0x4F5_66A0,
        len: 8,
        sha256: [
            0x6a, 0xb7, 0x4e, 0x4f, 0x03, 0x29, 0x86, 0xf0, 0x8d, 0x4c, 0x01, 0xf0, 0xa5, 0x4d, 0x97, 0xa8,
            0xcd, 0x11, 0xee, 0x09, 0xe2, 0x46, 0x26, 0xe0, 0x77, 0x17, 0xcc, 0xfe, 0xaf, 0xe3, 0x69, 0xa8,
        ],
        rip_relative: &[4],
        replacement: parked_traffic,
        original: &ORIGINAL_PARKED,
    },
];

fn scale(name: &str) -> Result<f32> {
    match std::env::var(name) {
        Ok(value) => parse_scale(&value).with_context(|| format!("reading {name}")),
        Err(std::env::VarError::NotPresent) => Ok(1.0),
        Err(error) => Err(error).with_context(|| format!("reading {name}")),
    }
}

fn parse_scale(value: &str) -> Result<f32> {
    let scale = value.trim().parse::<f32>()?;
    ensure!((0.0..=1.5).contains(&scale), "population multiplier outside 0.0 to 1.5");
    Ok(scale)
}

/// Apply the requested multipliers to this exact executable.
///
/// # Safety
/// None of the title's threads may be running yet.
pub(crate) unsafe fn install(hash: &str, image: &LoadedImage) -> Result<()> {
    let (crowd, traffic) = (scale(CROWD)?, scale(TRAFFIC)?);
    if crowd == 1.0 && traffic == 1.0 {
        return Ok(());
    }
    if !hash.eq_ignore_ascii_case(BUILD) {
        bail!("population scaling is unavailable for this title build");
    }

    let mut patches = Vec::with_capacity(SITES.len());
    for (index, site) in SITES.iter().enumerate() {
        if (index < 3 && crowd == 1.0) || (index >= 3 && traffic == 1.0) {
            continue;
        }
        let address = image.code_address(site.rva)?;
        image.code_address(site.rva + site.len - 1)?;
        // SAFETY: validated ends of an entry in the pinned executable's
        // mapped code, before title threads start. Copy before patching.
        let bytes = unsafe { std::slice::from_raw_parts(address as *const u8, site.len as usize) }.to_vec();
        ensure!(crate::header::sha256(&bytes) == site.sha256, "population entry mismatch for {}", site.name);
        patches.push((site, address, bytes));
    }
    for (site, address, bytes) in &patches {
        // SAFETY: these are the verified whole function entry
        // instructions and relocation offsets for this image. The wrapper
        // and original slot live for the process. No title thread runs yet.
        unsafe {
            larp_loader::detour(
                *address, bytes, site.rip_relative, site.replacement as *const () as usize, site.original,
            )
        }
        .with_context(|| format!("installing population hook for {}", site.name))?;
    }
    CAPACITY.store(crowd.min(1.0).to_bits(), Ordering::Release);
    PEDESTRIANS.store(crowd.to_bits(), Ordering::Release);
    VEHICLES.store(traffic.to_bits(), Ordering::Release);
    tracing::info!(crowd, traffic, installed = patches.len(), "ambient population adjusted");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn population_scale_accepts_the_vodka_value_and_rejects_invalid_values() {
        assert_eq!(parse_scale("0.75").unwrap(), 0.75);
        for bad in ["NaN", "inf", "-0.1", "1.51"] {
            assert!(parse_scale(bad).is_err());
        }
    }

    #[test]
    fn population_wrapper_scales_the_native_float_return() {
        extern "C" fn sample() -> f32 {
            0.5
        }
        ORIGINAL_ROAD.store(sample as *const () as usize, Ordering::Release);
        VEHICLES.store(0.75_f32.to_bits(), Ordering::Release);
        let value = road_traffic();
        VEHICLES.store(1.0_f32.to_bits(), Ordering::Release);
        ORIGINAL_ROAD.store(0, Ordering::Release);
        assert_eq!(value, 0.375);
    }
}
