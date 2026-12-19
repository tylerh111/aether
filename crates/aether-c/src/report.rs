//! `AetherReport`: a block's report, readable and (inside a report
//! callback) writable from C.

use std::ffi::{CString, c_char, c_int};

use aether::BlockReport;

use crate::{guard, obj, obj_mut, str_arg};

#[derive(Default)]
pub struct AetherReport {
    summary: CString,
    series: Vec<f64>,
}

impl AetherReport {
    pub fn from_report(r: BlockReport) -> Self {
        Self {
            summary: CString::new(r.summary.replace('\0', "\\0")).expect("NULs were replaced"),
            series: r.series,
        }
    }

    pub fn into_report(self) -> BlockReport {
        BlockReport {
            summary: self.summary.into_string().unwrap_or_default(),
            series: self.series,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_report_summary(report: *const AetherReport) -> *const c_char {
    guard(std::ptr::null(), || {
        Ok(unsafe { obj(report, "report") }?.summary.as_ptr())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_report_series(
    report: *const AetherReport,
    len: *mut usize,
) -> *const f64 {
    guard(std::ptr::null(), || {
        let report = unsafe { obj(report, "report") }?;
        if let Some(len) = unsafe { len.as_mut() } {
            *len = report.series.len();
        }
        Ok(if report.series.is_empty() {
            std::ptr::null()
        } else {
            report.series.as_ptr()
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_report_free(report: *mut AetherReport) {
    if !report.is_null() {
        drop(unsafe { Box::from_raw(report) });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_report_set_summary(
    report: *mut AetherReport,
    summary: *const c_char,
) -> c_int {
    guard(-1, || {
        let report = unsafe { obj_mut(report, "report") }?;
        report.summary = CString::new(unsafe { str_arg(summary, "summary") }?)?;
        Ok(0)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn aether_report_push(report: *mut AetherReport, value: f64) -> c_int {
    guard(-1, || {
        unsafe { obj_mut(report, "report") }?.series.push(value);
        Ok(0)
    })
}
