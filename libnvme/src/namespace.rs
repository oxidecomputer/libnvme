// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

use std::{ffi::CStr, ptr::NonNull};

use crate::{
    controller::{Controller, NvmeControllerError},
    controller_info::{NvmeInfoError, NvmeInfoErrorCode},
    error::{InternalError, LibraryError},
    lba::LbaFormat,
    util::FfiPtr,
};

use libnvme_sys::nvme::*;

pub enum NamespaceDiscoveryLevel {
    All,
    Allocated,
    Active,
    NotIgnored,
    BlkDev,
}

impl NamespaceDiscoveryLevel {
    fn as_ns_disc_level(&self) -> nvme_ns_disc_level_t {
        match self {
            NamespaceDiscoveryLevel::All => NVME_NS_DISC_F_ALL,
            NamespaceDiscoveryLevel::Allocated => NVME_NS_DISC_F_ALLOCATED,
            NamespaceDiscoveryLevel::Active => NVME_NS_DISC_F_ACTIVE,
            NamespaceDiscoveryLevel::NotIgnored => NVME_NS_DISC_F_NOT_IGNORED,
            NamespaceDiscoveryLevel::BlkDev => NVME_NS_DISC_F_BLKDEV,
        }
    }
}

pub struct NamespaceDiscovery<'a> {
    controller: &'a Controller<'a>,
    // Received from `nvme_ns_discover_init`, and freed on drop.
    iter: NonNull<nvme_ns_iter_t>,
}

impl<'a> Drop for NamespaceDiscovery<'a> {
    fn drop(&mut self) {
        // SAFETY: `iter` is not used after this.
        unsafe { nvme_ns_discover_fini(self.iter.as_ptr()) }
    }
}

impl<'a> NamespaceDiscovery<'a> {
    pub(crate) fn new(
        controller: &'a Controller<'_>,
        level: NamespaceDiscoveryLevel,
    ) -> Result<Self, NvmeControllerError> {
        let mut iter = std::ptr::null_mut();
        controller.check_result(
            // SAFETY: `controller.inner` is valid for as long as
            // `controller` is, which outlives the iterator.
            unsafe {
                nvme_ns_discover_init(
                    controller.inner,
                    level.as_ns_disc_level(),
                    &mut iter,
                )
            },
            || "failed to init nvme namespace discovery",
        )?;
        let iter = NonNull::new(iter).expect(
            "nvme_ns_discover_init succeeded without setting an iterator",
        );
        Ok(NamespaceDiscovery { controller, iter })
    }
}

impl<'a> Iterator for NamespaceDiscovery<'a> {
    type Item = Result<Namespace<'a>, NvmeControllerError>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut nvme_ns_disc: *const nvme_ns_disc_t = std::ptr::null();
        let state = unsafe {
            nvme_ns_discover_step(self.iter.as_ptr(), &mut nvme_ns_disc)
        };
        match state {
            NVME_ITER_VALID => {
                // SAFETY: On `NVME_ITER_VALID`, `nvme_ns_disc` points to
                // the entry found by the step.
                let nsid = unsafe { nvme_ns_disc_nsid(nvme_ns_disc) };
                let mut ns: *mut nvme_ns_t = std::ptr::null_mut();
                let result = self.controller.check_result(
                    unsafe {
                        nvme_ns_init(self.controller.inner, nsid, &mut ns)
                    },
                    || "failed to init nvme namespace",
                );
                Some(result.map(|_| Namespace {
                    inner: ns,
                    controller: self.controller,
                }))
            }
            NVME_ITER_DONE => None,
            NVME_ITER_ERROR => Some(Err(self
                .controller
                .fatal_context("failed to iterate nvme namespaces"))),
            invalid => unreachable!(
                "invalid nvme namespace iteration state ({invalid})",
            ),
        }
    }
}

pub struct Namespace<'a> {
    inner: *mut nvme_ns_t,
    controller: &'a Controller<'a>,
}

impl<'a> Drop for Namespace<'a> {
    fn drop(&mut self) {
        unsafe { nvme_ns_fini(self.inner) }
    }
}

impl<'a> Namespace<'a> {
    pub fn get_info(&self) -> Result<NamespaceInfo, NvmeControllerError> {
        let mut nvme_ns_info: *mut nvme_ns_info_t = std::ptr::null_mut();
        self.controller
            .check_result(
                unsafe { nvme_ns_info_snap(self.inner, &mut nvme_ns_info) },
                || "failed to get ns info snapshot",
            )
            .map(|_| unsafe { NamespaceInfo::from_raw(nvme_ns_info) })
    }

    pub fn blkdev_attach(&self) -> Result<(), NvmeControllerError> {
        self.controller
            .check_result(unsafe { nvme_ns_bd_attach(self.inner) }, || {
                "failed to attach blkdev to namespace"
            })
    }

    pub fn blkdev_detach(&self) -> Result<(), NvmeControllerError> {
        self.controller
            .check_result(unsafe { nvme_ns_bd_detach(self.inner) }, || {
                "failed to detach blkdev to namespace"
            })
    }
}

pub struct NamespaceInfo(*mut nvme_ns_info_t);

impl Drop for NamespaceInfo {
    fn drop(&mut self) {
        unsafe { nvme_ns_info_free(self.0) }
    }
}

impl NamespaceInfo {
    /// The namespace size in logical blocks.
    pub fn size(&self) -> Result<u64, NvmeInfoError> {
        let mut size = 0;
        self.check_result(
            unsafe { nvme_ns_info_size(self.0, &mut size) },
            || "failed to get size of NVMe namespace",
        )
        .map(|_| size)
    }

    /// The namespace size in bytes, computed as `nvmeadm list` does: the
    /// size in logical blocks times the current format's data size.
    pub fn size_bytes(&self) -> Result<u64, NvmeInfoError> {
        Ok(self.size()?.saturating_mul(self.current_format()?.data_size()))
    }

    pub fn current_format(&self) -> Result<LbaFormat<'_>, NvmeInfoError> {
        let mut lba: *const nvme_nvm_lba_fmt_t = std::ptr::null();
        self.check_result(
            unsafe { nvme_ns_info_curformat(self.0, &mut lba) },
            || "failed to get current format of NVMe namespace",
        )
        .map(|_| unsafe { LbaFormat::from_raw(lba) })
    }
}

impl LibraryError for NamespaceInfo {
    type Error = NvmeInfoError;

    fn get_errmsg(&self) -> String {
        let errmsg = unsafe { nvme_ns_info_errmsg(self.0) };
        unsafe { CStr::from_ptr(errmsg) }.to_string_lossy().to_string()
    }

    fn get_syserr(&self) -> i32 {
        unsafe { nvme_ns_info_syserr(self.0) }
    }

    fn current_error(&self, internal: InternalError) -> Self::Error {
        let raw = unsafe { nvme_ns_info_err(self.0) };
        NvmeInfoError::from_code_and_error(
            NvmeInfoErrorCode::from_raw(raw),
            internal,
        )
    }
}

impl FfiPtr for NamespaceInfo {
    type Ptr = *mut nvme_ns_info_t;

    unsafe fn from_raw(ptr: Self::Ptr) -> Self {
        NamespaceInfo(ptr)
    }
}
