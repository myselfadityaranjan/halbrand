//! Unpacks the parts of a Parquet file, and refuses those in which a few bytes could fill the
//! memory.

use std::fmt::Display;
use std::sync::Arc;

use bytes::Bytes;
use parquet::basic::{Compression, Encoding};
use parquet::column::page::{Page, PageMetadata, PageReader};
use parquet::errors::{ParquetError, Result as ParquetResult};
use parquet::file::metadata::ColumnChunkMetaData;
use parquet::file::serialized_reader::SerializedPageReader;

/// The pages of a column. Each is checked before anyone decodes it.
pub(crate) struct CheckedPages {
    stored: SerializedPageReader<Bytes>,
    is_packed: bool,
}

impl CheckedPages {
    pub(crate) fn new(
        file: &Bytes,
        column: &ColumnChunkMetaData,
        rows: usize,
    ) -> ParquetResult<Self> {
        let is_packed = match column.compression() {
            Compression::SNAPPY => true,
            Compression::UNCOMPRESSED => false,
            other => return Err(never_written("compression", other)),
        };
        // The library makes room for any size that a page claims, so it must not unpack them.
        let column = column.clone().into_builder();
        let column = column.set_compression(Compression::UNCOMPRESSED).build()?;
        Ok(Self {
            stored: SerializedPageReader::new(Arc::new(file.clone()), &column, rows, None)?,
            is_packed,
        })
    }
}

impl Iterator for CheckedPages {
    type Item = ParquetResult<Page>;

    fn next(&mut self) -> Option<Self::Item> {
        self.get_next_page().transpose()
    }
}

impl PageReader for CheckedPages {
    fn get_next_page(&mut self) -> ParquetResult<Option<Page>> {
        let page = self.stored.get_next_page()?;
        page.map(|page| checked(page, self.is_packed)).transpose()
    }

    fn peek_next_page(&mut self) -> ParquetResult<Option<PageMetadata>> {
        self.stored.peek_next_page()
    }

    fn skip_next_page(&mut self) -> ParquetResult<()> {
        self.stored.skip_next_page()
    }
}

fn never_written(what: &str, name: impl Display) -> ParquetError {
    ParquetError::General(format!(
        "it uses the {what} {name}, which Halbrand never writes"
    ))
}

fn checked(mut page: Page, is_packed: bool) -> ParquetResult<Page> {
    let encoding = page.encoding();
    // In others, a text can stand for the one before it, or a page can claim any number of texts.
    if !matches!(
        encoding,
        Encoding::PLAIN | Encoding::RLE | Encoding::RLE_DICTIONARY | Encoding::PLAIN_DICTIONARY
    ) {
        return Err(never_written("encoding", encoding));
    }
    match &mut page {
        Page::DataPage { buf, .. } | Page::DictionaryPage { buf, .. } if is_packed => {
            *buf = unpacked(buf)?;
        }
        // Earlier versions of Halbrand wrote these. What says which values are missing is as it is.
        Page::DataPageV2 {
            buf,
            is_compressed: true,
            def_levels_byte_len,
            rep_levels_byte_len,
            ..
        } if is_packed => {
            let levels = def_levels_byte_len.saturating_add(*rep_levels_byte_len) as usize;
            let mut whole = buf.slice(..levels.min(buf.len())).to_vec();
            whole.extend(unpacked(&buf.slice(whole.len()..))?);
            *buf = whole.into();
        }
        _ => {}
    }
    // The decoder makes room for as many texts as the page claims, and each takes four bytes.
    let is_dictionary = matches!(page, Page::DictionaryPage { .. });
    if is_dictionary && page.num_values() as usize > page.buffer().len() / 4 {
        return Err(ParquetError::General(
            "a dictionary has fewer texts than it claims".to_owned(),
        ));
    }
    Ok(page)
}

fn unpacked(bytes: &Bytes) -> ParquetResult<Bytes> {
    // So it is if every value is missing.
    if bytes.is_empty() {
        return Ok(Bytes::new());
    }
    // Three bytes stand for 64 at most.
    if snap::raw::decompress_len(bytes)? / 22 > bytes.len() {
        return Err(ParquetError::General(
            "a part of it is smaller than it claims".to_owned(),
        ));
    }
    Ok(snap::raw::Decoder::new().decompress_vec(bytes)?.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dictionary(num_values: u32, bytes: usize) -> Page {
        Page::DictionaryPage {
            buf: Bytes::from(vec![0; bytes]),
            num_values,
            encoding: Encoding::PLAIN,
            is_sorted: false,
        }
    }

    #[test]
    fn a_dictionary_cannot_claim_more_texts_than_it_has_room_for() {
        assert!(checked(dictionary(0, 0), false).is_ok());
        assert!(checked(dictionary(2, 8), false).is_ok());
        for (claimed, bytes) in [(1, 3), (3, 8), (u32::MAX, 8)] {
            let error = checked(dictionary(claimed, bytes), false).unwrap_err();
            let expected = "Parquet error: a dictionary has fewer texts than it claims";
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn only_the_encodings_that_halbrand_writes_are_read() {
        let with = |encoding| Page::DataPage {
            buf: Bytes::new(),
            num_values: 5,
            encoding,
            def_level_encoding: Encoding::RLE,
            rep_level_encoding: Encoding::RLE,
            statistics: None,
        };
        for encoding in [Encoding::PLAIN, Encoding::RLE, Encoding::RLE_DICTIONARY] {
            assert!(checked(with(encoding), false).is_ok(), "{encoding}");
        }
        for encoding in [
            Encoding::DELTA_BYTE_ARRAY,
            Encoding::DELTA_LENGTH_BYTE_ARRAY,
            Encoding::DELTA_BINARY_PACKED,
            Encoding::BYTE_STREAM_SPLIT,
        ] {
            let error = checked(with(encoding), false).unwrap_err().to_string();
            let expected = format!(
                "Parquet error: it uses the encoding {encoding}, which Halbrand never writes"
            );
            assert_eq!(error, expected);
        }
    }

    #[test]
    fn only_the_values_of_a_page_of_version_2_are_unpacked() {
        let read_as = |is_packed: bool, levels: &[u8], values: &[u8], def: u32| {
            let page = Page::DataPageV2 {
                buf: [levels, values].concat().into(),
                num_values: 2,
                encoding: Encoding::PLAIN,
                num_nulls: 0,
                num_rows: 2,
                def_levels_byte_len: def,
                rep_levels_byte_len: 1,
                is_compressed: true,
                statistics: None,
            };
            checked(page, is_packed).map(|page| page.buffer().clone())
        };
        let read = |levels: &[u8], values: &[u8], def: u32| read_as(true, levels, values, def);
        let packed = snap::raw::Encoder::new().compress_vec(b"values").unwrap();
        assert_eq!(read(b"abc", &packed, 2).unwrap(), "abcvalues");
        assert_eq!(read(b"abc", b"", 2).unwrap(), "abc");
        // A page can claim that this part is longer than all of it.
        assert_eq!(read(b"abc", b"", u32::MAX).unwrap(), "abc");
        // The column says whether anything is packed.
        assert_eq!(read_as(false, b"abc", b"values", 2).unwrap(), "abcvalues");
    }

    #[test]
    fn a_page_cannot_claim_more_than_its_bytes_can_stand_for() {
        // Nothing packs better than the same byte again and again.
        for size in [0, 1, 100, 1 << 20] {
            let plain = vec![b'x'; size];
            let packed = snap::raw::Encoder::new().compress_vec(&plain).unwrap();
            assert_eq!(unpacked(&packed.into()).unwrap(), plain);
        }
        // The size comes first: here it is 4 GiB - 1.
        let claim = b"\xff\xff\xff\xff\x0f\0x";
        let error = unpacked(&Bytes::from_static(claim)).unwrap_err();
        let expected = "Parquet error: a part of it is smaller than it claims";
        assert_eq!(error.to_string(), expected);
    }
}
