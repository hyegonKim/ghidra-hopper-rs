//! Bind runtime module addresses to ELF file positions, not just path/range.
use crate::macho_objc::MachOImage;
use serde_json::Value;

pub(crate) fn file_mapping_matches(
    image: &MachOImage,
    maps: &[Value],
    base: u64,
    address: u64,
    size: u64,
    permission: u8,
    path: &str,
) -> bool {
    let Some(offset) = address.checked_sub(base) else {
        return false;
    };
    let Ok(length) = usize::try_from(size) else {
        return false;
    };
    if length == 0 || !matches!(permission, 1 | 4) {
        return false;
    }
    image.segments.iter().any(|segment| {
        if !segment.permissions.is_some_and(|p| p & permission != 0)
            || segment.read_bytes(offset, length).is_none()
        {
            return false;
        }
        let Some(expected) = offset
            .checked_sub(segment.start_address)
            .and_then(|delta| segment.file_offset.checked_add(delta))
        else {
            return false;
        };
        maps.iter().filter_map(Value::as_str).any(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            if fields.len() < 6 || fields[5] != path || fields[1].len() != 4 {
                return false;
            }
            let Some((lo, hi)) = fields[0].split_once('-') else {
                return false;
            };
            let (Ok(start), Ok(end), Ok(file_offset), Ok(inode)) = (
                u64::from_str_radix(lo, 16),
                u64::from_str_radix(hi, 16),
                u64::from_str_radix(fields[2], 16),
                fields[4].parse::<u64>(),
            ) else {
                return false;
            };
            address >= start
                && address.checked_add(size).is_some_and(|n| n <= end)
                && inode != 0
                && fields[1].as_bytes()[if permission == 4 { 2 } else { 0 }]
                    == if permission == 4 { b'x' } else { b'r' }
                && address
                    .checked_sub(start)
                    .and_then(|delta| file_offset.checked_add(delta))
                    == Some(expected)
        })
    })
}
