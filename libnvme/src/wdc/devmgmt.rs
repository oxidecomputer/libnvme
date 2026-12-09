// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The format of the WDC Device Manageability log page, which WDC devices
//! share (`wdc_vsd_t` and `wdc_cbs_t` in illumos `sys/nvme/wdc.h`): a
//! sequence of entries, each a little-endian `u32` length that includes the
//! entry header, a `u32` identifier, and data. The first entry is the log
//! header: its length is that of the whole log and its identifier is the
//! log version. What an identifier means is up to the device.

use winnow::{
    binary::{le_u32, length_take},
    stream::Offset,
    token::take,
    Parser,
};

/// The length of the header that starts each record.
const HDR_LEN: u32 = 8;

/// Where and why a log is malformed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Malformed {
    /// Offset in the log of the record that is malformed.
    pub offset: usize,
    pub reason: &'static str,
}

#[derive(Debug)]
pub(super) struct Log<'a> {
    pub version: u32,
    pub entries: Entries<'a>,
}

impl<'a> Log<'a> {
    /// Returns the version of a log and an iterator over its entries. Bytes
    /// that follow the log's length are ignored.
    pub(super) fn parse(buf: &'a [u8]) -> Result<Self, Malformed> {
        let mut input = buf;
        let Record { id: version, data: rest } = Record::parse(&mut input)
            .map_err(|reason| Malformed { offset: 0, reason })?;
        Ok(Self { version, entries: Entries { buf, rest } })
    }
}

/// An iterator over the entries of a log.
#[derive(Debug)]
pub(super) struct Entries<'a> {
    /// The log from its first byte, which entry offsets are measured from.
    buf: &'a [u8],
    /// The entries that the iterator has not returned yet.
    rest: &'a [u8],
}

impl<'a> Iterator for Entries<'a> {
    type Item = Result<Entry<'a>, Malformed>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }
        let offset = self.rest.offset_from(&self.buf);
        match Record::parse(&mut self.rest) {
            Ok(Record { id, data }) => Some(Ok(Entry { offset, id, data })),
            Err(reason) => {
                // The iterator ends after it reports a malformed entry,
                // because `rest` no longer starts at an entry.
                self.rest = &[];
                Some(Err(Malformed { offset, reason }))
            }
        }
    }
}

#[derive(Debug)]
pub(super) struct Entry<'a> {
    /// Offset of the entry's header in the log.
    pub offset: usize,
    pub id: u32,
    pub data: &'a [u8],
}

/// A record in the WDC Device Manageability log (`wdc_vsd_t`).
///
/// A record consists of a 32-bit length, a 32-bit identifier, and data. The
/// length includes the length field itself, the identifier field, and the
/// data.
///
/// Each entry in the log is one of these records. The entire log is also one
/// of these records, where the identifier is the log version and the data
/// holds the entries.
struct Record<'a> {
    id: u32,
    data: &'a [u8],
}

impl<'a> Record<'a> {
    /// Returns the record at the start of `input`, or the reason that it is
    /// malformed.
    fn parse(input: &mut &'a [u8]) -> Result<Self, &'static str> {
        let len = le_u32.parse_next(input).map_err(|()| "truncated length")?;
        let id =
            le_u32.parse_next(input).map_err(|()| "truncated identifier")?;
        let data_len =
            len.checked_sub(HDR_LEN).ok_or("length shorter than the header")?;
        let data = take(data_len)
            .parse_next(input)
            .map_err(|()| "length extends past the data")?;
        Ok(Self { id, data })
    }
}

/// A counted byte string (`wdc_cbs_t`).
pub(super) struct CountedBytes<'a> {
    pub contents: &'a [u8],
}

impl<'a> CountedBytes<'a> {
    /// Returns the counted byte string that `data` holds, which is a `u32`
    /// length followed by that many bytes of contents.
    ///
    /// Up to 3 bytes of padding can follow the contents, because entries in
    /// the log are 4-byte aligned. Returns `None` if more bytes than that
    /// follow the contents, or if the length runs past the end of `data`.
    pub(super) fn parse(mut data: &'a [u8]) -> Option<Self> {
        let contents: Result<_, ()> = length_take(le_u32).parse_next(&mut data);
        let contents = contents.ok()?;
        (data.len() < 4).then_some(Self { contents })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn walks_entries() {
        // A version 3 log with a 4-byte entry and an empty one, then data
        // past the log's length.
        let buf = log(&[28, 3, 12, 0x10, 7, 8, 0x20, 0xffff_ffff]);
        let Log { version, entries } = Log::parse(&buf).unwrap();
        assert_eq!(version, 3);
        let entries: Vec<_> = entries
            .map(|e| e.unwrap())
            .map(|e| (e.offset, e.id, e.data.to_vec()))
            .collect();
        assert_eq!(
            entries,
            [(8, 0x10, 7u32.to_le_bytes().to_vec()), (20, 0x20, vec![])]
        );
    }

    #[test]
    fn reports_where_and_why_a_log_is_malformed() {
        let cases: [(&[u32], usize, &str); 6] = [
            // The log header is cut off after its length.
            (&[8], 0, "truncated identifier"),
            // The log's length is less than its own header.
            (&[4, 0], 0, "length shorter than the header"),
            // The log's length is more than the bytes read.
            (&[12, 0], 0, "length extends past the data"),
            // The entry is cut off after its length.
            (&[12, 0, 8], 8, "truncated identifier"),
            // The entry's length is less than its own header.
            (&[16, 0, 4, 0x10], 8, "length shorter than the header"),
            // The second entry's length runs past the log.
            (
                &[28, 0, 12, 0x10, 7, 12, 0x20],
                20,
                "length extends past the data",
            ),
        ];
        for (words, offset, reason) in cases {
            let buf = log(words);
            let entries: Result<Vec<_>, _> =
                Log::parse(&buf).and_then(|log| log.entries.collect());
            assert_eq!(
                entries.err(),
                Some(Malformed { offset, reason }),
                "{words:?}"
            );
        }
        // Fewer than four bytes cannot hold the log's length.
        assert_eq!(
            Log::parse(&[0x08, 0x00]).err(),
            Some(Malformed { offset: 0, reason: "truncated length" })
        );
    }

    #[test]
    fn entries_end_after_a_malformed_entry() {
        // The entry's length is less than its own header, and four more
        // bytes follow it.
        let buf = log(&[20, 0, 4, 0x10, 0xffff_ffff]);
        let mut entries = Log::parse(&buf).unwrap().entries;
        assert_eq!(
            entries.next().map(|e| e.err()),
            Some(Some(Malformed {
                offset: 8,
                reason: "length shorter than the header"
            }))
        );
        assert!(entries.next().is_none());
    }

    #[test]
    fn parses_a_counted_byte_string() {
        let CountedBytes { contents } =
            CountedBytes::parse(b"\x02\0\0\0hi\0\0").unwrap();
        assert_eq!(contents, b"hi");
        // Three bytes of padding follow the contents.
        let CountedBytes { contents } =
            CountedBytes::parse(b"\x01\0\0\0h\0\0\0").unwrap();
        assert_eq!(contents, b"h");
        // The length runs past the data.
        assert!(CountedBytes::parse(b"\x09\0\0\0hi\0\0").is_none());
        // Four bytes follow the contents, which is more than padding.
        assert!(CountedBytes::parse(b"\x02\0\0\0hi\0\0\0\0").is_none());
    }
}
