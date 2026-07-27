use std::collections::HashSet;
use std::io;
use std::os::raw::*;
use std::path::{Path, PathBuf};
use std::str::Utf8Error;
use std::sync::Arc;
use std::time::{Duration, Instant};

use percent_encoding::percent_decode;
use x11rb::protocol::xproto::{self, ConnectionExt};

use super::atoms::AtomName::None as DndNone;
use super::atoms::*;
use super::{util, CookieResultExt, X11Error, XConnection};

#[derive(Debug, Clone, Copy)]
pub enum DndState {
    Accepted,
    Rejected,
}

#[derive(Debug)]
pub enum DndDataParseError {
    EmptyData,
    InvalidUtf8(#[allow(dead_code)] Utf8Error),
    HostnameSpecified(#[allow(dead_code)] String),
    UnexpectedProtocol(#[allow(dead_code)] String),
    UnresolvablePath(#[allow(dead_code)] io::Error),
    DataTooLarge,
}

impl From<Utf8Error> for DndDataParseError {
    fn from(e: Utf8Error) -> Self {
        DndDataParseError::InvalidUtf8(e)
    }
}

impl From<io::Error> for DndDataParseError {
    fn from(e: io::Error) -> Self {
        DndDataParseError::UnresolvablePath(e)
    }
}

pub struct Dnd {
    xconn: Arc<XConnection>,
    // Populated by XdndEnter event handler
    pub version: Option<c_long>,
    pub type_list: Option<Vec<xproto::Atom>>,
    // Populated by XdndPosition event handler
    pub source_window: Option<xproto::Window>,
    // Populated by SelectionNotify event handler (triggered by XdndPosition event handler)
    pub result: Option<Result<Vec<PathBuf>, DndDataParseError>>,
    pub incremental: Option<IncrementalTransfer>,
    pub drop_requested: bool,
    pub selection_requested: bool,
    drop_deadline: Option<Instant>,
}

pub struct IncrementalTransfer {
    window: xproto::Window,
    data: Vec<c_uchar>,
}

const MAX_INCREMENTAL_DND_BYTES: usize = 128 * 1024 * 1024;
const DND_TRANSFER_TIMEOUT: Duration = Duration::from_secs(15);

impl Dnd {
    pub fn new(xconn: Arc<XConnection>) -> Result<Self, X11Error> {
        Ok(Dnd {
            xconn,
            version: None,
            type_list: None,
            source_window: None,
            result: None,
            incremental: None,
            drop_requested: false,
            selection_requested: false,
            drop_deadline: None,
        })
    }

    pub fn reset(&mut self) {
        self.version = None;
        self.type_list = None;
        self.source_window = None;
        self.result = None;
        self.incremental = None;
        self.drop_requested = false;
        self.selection_requested = false;
        self.drop_deadline = None;
    }

    pub fn begin_drop_wait(&mut self) {
        self.drop_requested = true;
        self.drop_deadline = Some(Instant::now() + DND_TRANSFER_TIMEOUT);
    }

    pub fn transfer_expired(&self) -> bool {
        self.drop_deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
    }

    pub fn retry_selection(&mut self) {
        self.result = None;
        self.incremental = None;
        self.selection_requested = false;
        self.drop_deadline = None;
    }

    pub unsafe fn send_status(
        &self,
        this_window: xproto::Window,
        target_window: xproto::Window,
        state: DndState,
    ) -> Result<(), X11Error> {
        let atoms = self.xconn.atoms();
        let (accepted, action) = match state {
            DndState::Accepted => (1, atoms[XdndActionPrivate]),
            DndState::Rejected => (0, atoms[DndNone]),
        };
        self.xconn
            .send_client_msg(
                target_window,
                target_window,
                atoms[XdndStatus] as _,
                None,
                [this_window, accepted, 0, 0, action as _],
            )?
            .ignore_error();

        Ok(())
    }

    pub unsafe fn send_finished(
        &self,
        this_window: xproto::Window,
        target_window: xproto::Window,
        state: DndState,
    ) -> Result<(), X11Error> {
        let atoms = self.xconn.atoms();
        let (accepted, action) = match state {
            DndState::Accepted => (1, atoms[XdndActionPrivate]),
            DndState::Rejected => (0, atoms[DndNone]),
        };
        self.xconn
            .send_client_msg(
                target_window,
                target_window,
                atoms[XdndFinished] as _,
                None,
                [this_window, accepted, action as _, 0, 0],
            )?
            .ignore_error();

        Ok(())
    }

    pub unsafe fn get_type_list(
        &self,
        source_window: xproto::Window,
    ) -> Result<Vec<xproto::Atom>, util::GetPropertyError> {
        let atoms = self.xconn.atoms();
        self.xconn.get_property(
            source_window,
            atoms[XdndTypeList],
            xproto::Atom::from(xproto::AtomEnum::ATOM),
        )
    }

    pub unsafe fn convert_selection(&mut self, window: xproto::Window, time: xproto::Timestamp) {
        let atoms = self.xconn.atoms();
        self.selection_requested = true;
        self.xconn
            .xcb_connection()
            .convert_selection(
                window,
                atoms[XdndSelection],
                atoms[TextUriList],
                atoms[XdndSelection],
                time,
            )
            .expect_then_ignore_error("Failed to send XdndSelection event")
    }

    pub unsafe fn read_data(
        &self,
        window: xproto::Window,
    ) -> Result<Vec<c_uchar>, util::GetPropertyError> {
        let atoms = self.xconn.atoms();
        self.xconn
            .get_property(window, atoms[XdndSelection], atoms[TextUriList])
    }

    pub unsafe fn begin_incremental(&mut self, window: xproto::Window) {
        let atoms = self.xconn.atoms();
        self.incremental = Some(IncrementalTransfer {
            window,
            data: Vec::new(),
        });
        self.xconn
            .xcb_connection()
            .delete_property(window, atoms[XdndSelection])
            .expect_then_ignore_error("Failed to start incremental XDND transfer");
    }

    pub unsafe fn read_incremental_chunk(
        &mut self,
        window: xproto::Window,
    ) -> Result<Option<Result<Vec<PathBuf>, DndDataParseError>>, util::GetPropertyError> {
        let Some(transfer) = self.incremental.as_mut() else {
            return Ok(None);
        };
        if transfer.window != window {
            return Ok(None);
        }

        let atoms = self.xconn.atoms();
        let reply = self
            .xconn
            .xcb_connection()
            .get_property(
                true,
                window,
                atoms[XdndSelection],
                atoms[TextUriList],
                0,
                u32::MAX,
            )?
            .reply()?;
        if reply.type_ != atoms[TextUriList] {
            return Err(util::GetPropertyError::TypeMismatch(reply.type_));
        }
        if reply.format != 8 {
            return Err(util::GetPropertyError::FormatMismatch(reply.format.into()));
        }

        if reply.value.is_empty() {
            let data = std::mem::take(&mut transfer.data);
            self.incremental = None;
            return Ok(Some(parse_uri_list(&data)));
        }
        if append_incremental_data(&mut transfer.data, &reply.value).is_err() {
            self.incremental = None;
            return Ok(Some(Err(DndDataParseError::DataTooLarge)));
        }
        Ok(None)
    }

    pub fn parse_data(&self, data: &[c_uchar]) -> Result<Vec<PathBuf>, DndDataParseError> {
        parse_uri_list(data)
    }
}

fn parse_uri_list(data: &[c_uchar]) -> Result<Vec<PathBuf>, DndDataParseError> {
    if data.is_empty() {
        return Err(DndDataParseError::EmptyData);
    }

    let text = std::str::from_utf8(data)?;
    let mut paths = Vec::new();
    let mut seen = HashSet::new();
    let mut first_error = None;

    for encoded_uri in text.lines().map(str::trim).filter(|line| {
        !line.is_empty() && !line.starts_with('#')
    }) {
        let uri = match percent_decode(encoded_uri.as_bytes()).decode_utf8() {
            Ok(uri) => uri,
            Err(error) => {
                first_error.get_or_insert(DndDataParseError::InvalidUtf8(error));
                continue;
            }
        };
        let path_str = if let Some(remainder) = uri.strip_prefix("file://") {
            if let Some(path) = remainder.strip_prefix('/') {
                format!("/{path}")
            } else if remainder
                .get(..10)
                .is_some_and(|host| host.eq_ignore_ascii_case("localhost/"))
            {
                format!("/{}", &remainder[10..])
            } else {
                first_error.get_or_insert_with(|| {
                    DndDataParseError::HostnameSpecified(remainder.to_owned())
                });
                continue;
            }
        } else if let Some(path) = uri.strip_prefix("file:") {
            path.to_owned()
        } else {
            first_error
                .get_or_insert_with(|| DndDataParseError::UnexpectedProtocol(uri.into_owned()));
            continue;
        };

        match Path::new(&path_str).canonicalize() {
            Ok(path) if seen.insert(path.clone()) => paths.push(path),
            Ok(_) => {}
            Err(error) => {
                first_error.get_or_insert(DndDataParseError::UnresolvablePath(error));
            }
        }
    }

    if paths.is_empty() {
        Err(first_error.unwrap_or(DndDataParseError::EmptyData))
    } else {
        Ok(paths)
    }
}

fn append_incremental_data(
    data: &mut Vec<c_uchar>,
    chunk: &[c_uchar],
) -> Result<(), DndDataParseError> {
    if data.len().saturating_add(chunk.len()) > MAX_INCREMENTAL_DND_BYTES {
        return Err(DndDataParseError::DataTooLarge);
    }
    data.extend_from_slice(chunk);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incremental_buffer_accepts_a_fifty_thousand_file_uri_list() {
        let line = b"file:///tmp\r\n";
        let mut payload = Vec::new();
        for _ in 0..50_000 {
            append_incremental_data(&mut payload, line).unwrap();
        }
        assert_eq!(payload.len(), line.len() * 50_000);
        assert!(payload.len() < MAX_INCREMENTAL_DND_BYTES);
    }

    #[test]
    fn incremental_buffer_rejects_unbounded_payloads() {
        let mut payload = vec![0; MAX_INCREMENTAL_DND_BYTES];
        assert!(append_incremental_data(&mut payload, b"x").is_err());
    }

    #[test]
    fn uri_list_accepts_lf_comments_localhost_and_skips_bad_entries() {
        let current = std::env::current_dir().unwrap().canonicalize().unwrap();
        let encoded = current.to_string_lossy().replace(' ', "%20");
        let payload = format!(
            "# Dolphin drag\nfile://localhost{encoded}\nfile:///definitely/missing/ahe-file\n"
        );

        assert_eq!(parse_uri_list(payload.as_bytes()).unwrap(), vec![current]);
    }

    #[test]
    fn uri_list_rejects_a_payload_without_a_valid_local_file() {
        let error = parse_uri_list(b"https://example.invalid/file\nfile://remotehost/tmp/file\n");
        assert!(error.is_err());
    }
}
