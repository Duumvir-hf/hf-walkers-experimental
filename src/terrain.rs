//! Flat battle ground.
//!
//! The battle ground is generated at scene start by `generateCityLandscape`
//! (`0x1402eeb90`), from two globals that `SCR_COMBAT` sets in code:
//! `LVL_LANDSCAPE_L1` (`0x1403c2b70`, noise amplitude, random 200..800) and
//! `LVL_LANDSCAPE_HILL` (`0x147fc6fa0`, cosine hill amplitude, random 0..1).
//! A level file cannot make the ground flat because the scene overwrites both.
//!
//! The trampoline zeroes both globals at the function's entry, then replays the
//! stolen `MOV [RSP+8],RBX` and continues at `0x1402eeb95`. `ZERO` (`0x1403c2b74`,
//! `200.0`) sits immediately after `L1`, and the city size (`0x147fc6fa4`) right
//! after `HILL`, so both stores are four bytes and nothing else is touched.
//!
//! This is the `hf_wrap` recipe (`docs/DESIGN.md`, `flat_ground_trampoline`).
//! `L1 = HILL = 0` still leaves the generator's own small wobble (about +-20),
//! i.e. a straight, level strip rather than a pixel-perfect edge.

use patchy::Trampoline;

/// `generateCityLandscape` entry: its first instruction is `MOV [RSP+8],RBX`.
pub(crate) const SITE: usize = 0x1_402e_eb90;
pub(crate) const STOLEN: [u8; 5] = [0x48, 0x89, 0x5c, 0x24, 0x08];
pub(crate) const CONTINUATION: usize = 0x1_402e_eb95;

/// `LVL_LANDSCAPE_L1` (noise amplitude) and `LVL_LANDSCAPE_HILL` (cosine hill amplitude).
const LANDSCAPE_L1: usize = 0x1_403c_2b70;
const LANDSCAPE_HILL: usize = 0x1_47fc_6fa0;

/// Zeroes `L1` and `HILL`, then replays the entry and returns to the generator.
pub(crate) fn trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();
    for address in [LANDSCAPE_L1, LANDSCAPE_HILL] {
        trampoline.bytes(&[0x48, 0xb8]); // MOV RAX, imm64
        trampoline.bytes(&(address as u64).to_le_bytes());
        trampoline.bytes(&[0xc7, 0x00, 0x00, 0x00, 0x00, 0x00]); // MOV dword [RAX], 0
    }
    trampoline.bytes(&STOLEN);
    trampoline.relative_jump(CONTINUATION);
    trampoline
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_site_is_the_generator_entry() {
        assert_eq!(SITE, 0x1402eeb90);
        assert_eq!(CONTINUATION, SITE + STOLEN.len());
        assert_eq!(STOLEN, [0x48, 0x89, 0x5c, 0x24, 0x08], "MOV [RSP+8],RBX");
    }

    #[test]
    fn the_flat_ground_trampoline_zeroes_both_amplitudes() {
        let bytes = trampoline().build(0x1_5000_0000).unwrap();
        for address in [LANDSCAPE_L1, LANDSCAPE_HILL] {
            let mut expected = vec![0x48, 0xb8];
            expected.extend_from_slice(&(address as u64).to_le_bytes());
            assert!(
                bytes
                    .windows(expected.len())
                    .any(|window| window == expected),
                "{address:#x} is written"
            );
        }
        // The stores must be four-byte writes: the neighbouring globals sit immediately after.
        assert!(bytes
            .windows(6)
            .any(|window| window == [0xc7, 0x00, 0, 0, 0, 0]));
        assert!(bytes.windows(STOLEN.len()).any(|window| window == STOLEN));
        assert_eq!(bytes[bytes.len() - 5], 0xe9, "ends with the jump back");
    }
}
