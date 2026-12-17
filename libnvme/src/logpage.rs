// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use std::{ffi::CStr, marker::PhantomData};

use libnvme_sys::nvme::*;

use crate::{
    controller::{Controller, NvmeControllerError},
    error::LibraryError,
    wdc::{sn840::Sn840LogPage, WdcLogPage},
};

struct NvmeLogReq<'a> {
    inner: *mut nvme_log_req_t,
    // The log page being requested
    page_name: LogPageName,
    // This is the discovery information that libnvme returned with the request.
    disc: NvmeLogDisc<'a>,
    // This is the `Controller` the log request was created from.
    controller: &'a Controller<'a>,
}

impl<'a> NvmeLogReq<'a> {
    /// Creates a request for the named log page.
    fn new(
        controller: &'a Controller<'a>,
        name: LogPageName,
    ) -> Result<Self, NvmeControllerError> {
        let mut disc_ptr = std::ptr::null_mut();
        let mut req_ptr = std::ptr::null_mut();

        controller.check_result(
            unsafe {
                nvme_log_req_init_by_name(
                    controller.inner,
                    name.as_cstr().as_ptr(),
                    0,
                    &mut disc_ptr,
                    &mut req_ptr,
                )
            },
            || format!("failed to get logpage {:?}", name),
        )?;

        Ok(NvmeLogReq {
            inner: req_ptr,
            page_name: name,
            disc: NvmeLogDisc { inner: disc_ptr, _phantom: PhantomData },
            controller,
        })
    }

    /// Returns the number of bytes needed to store the log page, which for a
    /// variable length log page is determined by executing the request.
    fn size(&mut self) -> Result<usize, NvmeControllerError> {
        let mut len = 0;
        match unsafe { nvme_log_disc_size(self.disc.inner, &mut len) } {
            NVME_LOG_SIZE_K_VAR => {
                // We have a log page with variable length. We need to determine
                // the actual size.
                let mut actual_size_needed = 0;
                let len = len.try_into().expect("32-bit systems unsupported");
                let mut buf = vec![0; len];

                self.exec_into(&mut buf)?;
                self.controller.check_result(
                    unsafe {
                        nvme_log_disc_calc_size(
                            self.disc.inner,
                            &mut actual_size_needed,
                            buf.as_mut_ptr().cast(),
                            len,
                        )
                    },
                    || {
                        format!(
                            "failed to determine full log page length for {:?}",
                            self.page_name
                        )
                    },
                )?;

                Ok(actual_size_needed
                    .try_into()
                    .expect("32-bit systems unsupported"))
            }
            _ => Ok(len.try_into().expect("32-bit systems unsupported")),
        }
    }

    /// Executes the request and writes the log page into `buf`.
    fn exec_into(&mut self, buf: &mut [u8]) -> Result<(), NvmeControllerError> {
        self.controller.check_result(
            unsafe {
                nvme_log_req_set_output(
                    self.inner,
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                )
            },
            || {
                format!(
                    "failed to set log request output of {} bytes for {:?}",
                    buf.len(),
                    self.page_name
                )
            },
        )?;
        let executed = self.controller.check_result(
            unsafe { nvme_log_req_exec(self.inner) },
            || {
                format!(
                    "failed to execute log request of {} bytes for {:?}",
                    buf.len(),
                    self.page_name
                )
            },
        );
        // The output is cleared even when the request failed, so that the
        // request does not point into `buf` after this function returns.
        let cleared = self.controller.check_result(
            unsafe { nvme_log_req_clear_output(self.inner) },
            || {
                format!(
                    "failed to clear log request output for {:?}",
                    self.page_name
                )
            },
        );
        executed?;
        cleared
    }
}

impl<'a> Drop for NvmeLogReq<'a> {
    fn drop(&mut self) {
        unsafe { nvme_log_req_fini(self.inner) }
    }
}

pub(crate) struct NvmeLogDisc<'a> {
    pub(crate) inner: *mut nvme_log_disc_t,
    // This is the `Controller` the log disc was created from.
    _phantom: PhantomData<&'a Controller<'a>>,
}

impl<'a> Drop for NvmeLogDisc<'a> {
    fn drop(&mut self) {
        unsafe { nvme_log_disc_free(self.inner) }
    }
}

/// The largest log page we will fetch: the illumos nvme driver's limit on the
/// size of a log page (`nvme_log_page_max_size` in
/// `uts/common/io/nvme/nvme_validate.c`). A larger size reported by a
/// device can not be read, so return an error before allocating a buffer for
/// it.
pub(crate) const LOG_PAGE_MAX_SIZE: usize = 1024 * 1024;

/// Errors from [`Controller::get_logpage_bytes`].
pub(crate) enum LogPageBytesError {
    Controller(NvmeControllerError),
    TooLarge { size: usize },
}

impl From<NvmeControllerError> for LogPageBytesError {
    fn from(e: NvmeControllerError) -> Self {
        LogPageBytesError::Controller(e)
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum LogPageName {
    Firmware,
    Health,
    Wdc(WdcLogPage),
}

impl LogPageName {
    fn as_cstr(&self) -> &CStr {
        match self {
            LogPageName::Firmware => c"firmware",
            LogPageName::Health => c"health",
            LogPageName::Wdc(WdcLogPage::Sn840(page)) => match page {
                Sn840LogPage::DevMgmt => c"wdc/devmgmt",
                Sn840LogPage::Eol => c"wdc/eol",
            },
        }
    }
}

impl<'a> Controller<'a> {
    /// Fetch a log page into a buffer of the size libnvme reports, which for
    /// variable length log pages is determined from the page itself.
    ///
    /// That size comes from the device, so it is checked against
    /// [`LOG_PAGE_MAX_SIZE`] before anything is allocated.
    pub(crate) fn get_logpage_bytes(
        &self,
        name: LogPageName,
    ) -> Result<Vec<u8>, LogPageBytesError> {
        let mut req = NvmeLogReq::new(self, name)?;
        let size = req.size()?;
        if size > LOG_PAGE_MAX_SIZE {
            return Err(LogPageBytesError::TooLarge { size });
        }
        let mut buf = vec![0u8; size];
        req.exec_into(&mut buf)?;
        Ok(buf)
    }
}
