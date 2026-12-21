// gcal-importer.c
//
// Copyright 2021 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use gio::prelude::*;

use crate::i18n::gettext;

/// `I_CAL_ERROR`: domain of the `ICalErrorEnum` errors the importer returns
/// (`G_DEFINE_QUARK (ICalErrorEnum, i_cal_error)`).
pub fn i_cal_error_quark() -> glib::Quark {
    glib::Quark::from_str("ICalErrorEnum")
}

fn i_cal_error_enum_to_string(ical_error: eds::ffi::ICalErrorEnum) -> String {
    match ical_error {
        eds::ffi::I_CAL_NO_ERROR => gettext("No error"),

        eds::ffi::I_CAL_BADARG_ERROR => gettext("Bad argument to function"),

        eds::ffi::I_CAL_NEWFAILED_ERROR | eds::ffi::I_CAL_ALLOCATION_ERROR => {
            gettext("Failed to allocate a new object in memory")
        }

        eds::ffi::I_CAL_MALFORMEDDATA_ERROR => gettext("File is malformed, invalid, or corrupted"),

        eds::ffi::I_CAL_PARSE_ERROR => gettext("Failed to parse the calendar contents"),

        eds::ffi::I_CAL_FILE_ERROR => gettext("Failed to read file"),

        // I_CAL_INTERNAL_ERROR, I_CAL_USAGE_ERROR, I_CAL_UNIMPLEMENTED_ERROR, I_CAL_UNKNOWN_ERROR
        _ => gettext("Internal error"),
    }
}

fn i_cal_error(ical_error: eds::ffi::ICalErrorEnum) -> glib::Error {
    glib::Error::with_domain(i_cal_error_quark(), ical_error, &i_cal_error_enum_to_string(ical_error))
}

fn guess_file_encoding(contents: &[u8]) -> &'static str {
    let length = contents.len();

    if length >= 4 && contents[..4] == [0xFF, 0xFE, 0x00, 0x00] {
        // UTF-32LE case
        "UTF-32LE"
    } else if length >= 4 && contents[..4] == [0x00, 0x00, 0xFE, 0xFF] {
        // UTF-32BE case
        "UTF-32BE"
    } else if length > 2 && contents[..2] == [0xFF, 0xFE] {
        // UTF-16LE case
        "UTF-16LE"
    } else if length > 2 && contents[..2] == [0xFE, 0xFF] {
        // UTF-16BE case
        "UTF-16BE"
    } else {
        "UTF-8"
    }
}

fn read_file_in_thread(file: &gio::File, cancellable: &gio::Cancellable) -> Result<eds::ICalComponent, glib::Error> {
    let file_info = file.query_info(
        gio::FILE_ATTRIBUTE_STANDARD_CONTENT_TYPE,
        gio::FileQueryInfoFlags::NONE,
        Some(cancellable),
    )?;

    if file_info.content_type().as_deref() != Some("text/calendar") {
        return Err(glib::Error::new(glib::FileError::Failed, &gettext("File is not an iCalendar (.ics) file")));
    }

    // C passes a NULL path (non-native file) on to g_file_get_contents(), which fails with a
    // critical; an empty path fails with a regular error instead.
    let path = file.path().unwrap_or_default();
    let contents = glib::file_get_contents(path)?;

    let encoding = guess_file_encoding(&contents);

    let contents: Vec<u8> = if encoding != "UTF-8" {
        match glib::convert(&contents, "UTF-8", encoding) {
            Ok((content_converted, _)) => content_converted.to_vec(),
            Err(glib::CvtError::Convert(error) | glib::CvtError::IllegalSequence { source: error, .. }) => return Err(error),
        }
    } else {
        contents.to_vec()
    };

    // C asserts here (g_assert (g_utf8_validate (...))), aborting on files that are not UTF-8;
    // they are reported as malformed instead.
    let Ok(contents) = std::str::from_utf8(&contents) else {
        return Err(i_cal_error(eds::ffi::I_CAL_MALFORMEDDATA_ERROR));
    };

    // C hands the NUL-terminated buffer to libical, which stops at the first NUL.
    let contents = contents.split('\0').next().unwrap_or_default();

    let component = eds::i_cal_parser_parse_string(contents);
    let ical_error = eds::i_cal_errno_return();

    if ical_error != eds::ffi::I_CAL_NO_ERROR {
        return Err(i_cal_error(ical_error));
    }

    component.ok_or_else(|| i_cal_error(eds::ffi::I_CAL_MALFORMEDDATA_ERROR))
}

/// Cancels the worker thread's operations when the future is dropped.
struct CancelOnDrop(gio::Cancellable);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// Reads and parses `file` in a thread; the top-level iCalendar component.
/// Dropping the future cancels the import.
pub async fn gcal_importer_import_file(file: &gio::File) -> Result<eds::ICalComponent, glib::Error> {
    let file = file.clone();

    let cancellable = gio::Cancellable::new();
    let _cancel_on_drop = CancelOnDrop(cancellable.clone());

    // The component is built in the worker thread and only used here afterwards
    let handle = gio::spawn_blocking(move || read_file_in_thread(&file, &cancellable).map(eds::Handoff::new));

    match handle.await {
        Ok(result) => result.map(eds::Handoff::into_inner),
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guess_file_encoding_from_bom() {
        // A UTF-32 byte order mark is 4 bytes; a file can be just that.
        assert_eq!(guess_file_encoding(&[0xFF, 0xFE, 0x00, 0x00]), "UTF-32LE");
        assert_eq!(guess_file_encoding(&[0x00, 0x00, 0xFE, 0xFF]), "UTF-32BE");
        assert_eq!(guess_file_encoding(&[0xFF, 0xFE, 0x00, 0x00, b'B', 0x00, 0x00, 0x00]), "UTF-32LE");
        assert_eq!(guess_file_encoding(&[0xFF, 0xFE, b'B', 0x00]), "UTF-16LE");
        assert_eq!(guess_file_encoding(&[0xFE, 0xFF, 0x00, b'B']), "UTF-16BE");
        assert_eq!(guess_file_encoding(b"BEGIN:VCALENDAR"), "UTF-8");
    }
}
