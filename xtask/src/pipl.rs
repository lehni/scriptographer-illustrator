//! The plug-in's property list (PiPL), which Illustrator reads from
//! Contents/Resources/pipl/plugin.pipl to find the plug-in: its kind, its name and its entry point.
//!
//! The file holds a count of property lists, then each list's version and count of properties, then
//! each property's vendor, key, id, length and value, padded to four bytes; numbers are big-endian.

/// The plug-in's one property list.
pub fn encode(name: &str, entry_point: &str) -> Vec<u8> {
    let properties = [
        // A PICA plug-in, called through its entry point with the version 2 interface.
        (*b"kind", b"SPEA".to_vec()),
        (*b"ivrs", 2u32.to_be_bytes().to_vec()),
        // The entry point with four NULs, as Adobe's own tool writes it.
        (*b"mi32", c_string(&format!("{entry_point}\0\0\0"))),
        (*b"pinm", c_string(name)),
    ];
    let mut bytes = Vec::new();
    bytes.extend(1u32.to_be_bytes());
    bytes.extend(0u32.to_be_bytes());
    bytes.extend((properties.len() as u32).to_be_bytes());
    for (key, value) in properties {
        bytes.extend(b"ADBE");
        bytes.extend(key);
        bytes.extend(0u32.to_be_bytes());
        bytes.extend((value.len() as u32).to_be_bytes());
        bytes.extend(value);
    }
    bytes
}

/// A NUL-terminated string, padded with NULs to four bytes.
fn c_string(text: &str) -> Vec<u8> {
    let mut bytes = text.as_bytes().to_vec();
    bytes.push(0);
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads the properties back as Illustrator walks them: each one's length leads to the next.
    fn properties(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        let number = |at: usize| {
            u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
        };
        assert_eq!(number(0), 1);
        let mut at = 12;
        let mut properties = Vec::new();
        for _ in 0..number(8) {
            let key = String::from_utf8_lossy(&bytes[at + 4..at + 8]).into_owned();
            let length = number(at + 12);
            properties.push((key, bytes[at + 16..at + 16 + length].to_vec()));
            at += 16 + length;
        }
        assert_eq!(at, bytes.len());
        properties
    }

    #[test]
    fn names_stay_terminated_and_aligned() {
        // Names of every length modulo four, as padding differs for each.
        for name in ["Scri", "Scrip", "Script", "Scripto"] {
            let properties = properties(&encode(name, "PluginMain"));
            let (_, value) = properties.iter().find(|(key, _)| key == "pinm").unwrap();
            assert_eq!(value.len() % 4, 0);
            assert!(value.starts_with(name.as_bytes()) && value[name.len()] == 0);
        }
    }
}
