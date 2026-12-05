// SPDX-License-Identifier: MPL-2.0

//! The one source of randomness for sign-in secrets (PKCE verifiers and
//! OAuth `state`). It never falls back to values built from the time or the
//! process: if the OS source can't be read, the sign-in fails instead.

use std::io::Read as _;
use std::path::Path;

const OS_RANDOM: &str = "/dev/urandom";

/// `N` bytes from the OS random source, or an error that ends the sign-in.
pub fn bytes<const N: usize>() -> Result<[u8; N], String> {
    bytes_from(Path::new(OS_RANDOM))
}

fn bytes_from<const N: usize>(source: &Path) -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    std::fs::File::open(source)
        .and_then(|mut file| file.read_exact(&mut bytes))
        .map_err(|error| {
            format!(
                "couldn't read OS randomness from {}: {error}",
                source.display()
            )
        })?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_randomness_gives_distinct_values() {
        let a: [u8; 64] = bytes().unwrap();
        let b: [u8; 64] = bytes().unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn a_missing_source_fails_instead_of_falling_back() {
        let error = bytes_from::<32>(Path::new("/nonexistent/ledger-random")).unwrap_err();
        assert!(error.contains("randomness"), "{error}");
    }

    #[test]
    fn a_short_source_fails_instead_of_falling_back() {
        // /dev/null is readable but returns no bytes.
        assert!(bytes_from::<32>(Path::new("/dev/null")).is_err());
    }
}
