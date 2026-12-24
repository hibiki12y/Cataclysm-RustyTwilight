//! All BN `computer_action` and `computer_failure_type` names from
//! `src/computer.h` / `src/computer.cpp`, plus original option metadata.

use serde::{Deserialize, Serialize};

/// Every `computer_action` variant from BN `src/computer.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ComputerAction {
    Null,
    AmigaraLog,
    AmigaraStart,
    BloodAnal,
    Cascade,
    CompleteDisableExternalPower,
    Conveyor,
    DataAnal,
    DeactivateShockVent,
    Disconnect,
    DownloadSoftware,
    ElevatorOn,
    EmergMess,
    EmergRefCenter,
    ExtractRadSource,
    Geiger,
    Irradiator,
    ListBionics,
    Lock,
    MapSewer,
    MapSubway,
    Maps,
    MissDisarm,
    Open,
    OpenDisarm,
    Portal,
    RadioArchive,
    Release,
    ReleaseBionics,
    ReleaseDisarm,
    RepeaterMod,
    Research,
    Sample,
    Shutters,
    Sr1Mess,
    Sr2Mess,
    Sr3Mess,
    Sr4Mess,
    #[serde(rename = "srcf_1_mess")]
    Srcf1Mess,
    #[serde(rename = "srcf_2_mess")]
    Srcf2Mess,
    #[serde(rename = "srcf_3_mess")]
    Srcf3Mess,
    SrcfElevator,
    SrcfSeal,
    SrcfSealOrder,
    Terminate,
    Toll,
    TowerUnresponsive,
    Unlock,
    UnlockDisarm,
    UnlockLabpass,
}

impl ComputerAction {
    /// Whether CRT has a handler for this terminal command. Actions without a
    /// handler stay dormant and cannot be selected.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn is_supported(self) -> bool {
        matches!(
            self,
            Self::DownloadSoftware
                | Self::CompleteDisableExternalPower
                | Self::RepeaterMod
                | Self::AmigaraLog
                | Self::AmigaraStart
                | Self::BloodAnal
                | Self::Conveyor
                | Self::DataAnal
                | Self::ExtractRadSource
                | Self::Irradiator
                | Self::MapSewer
                | Self::MapSubway
                | Self::Maps
                | Self::Release
                | Self::ReleaseBionics
                | Self::Sample
                | Self::Shutters
                | Self::Sr1Mess
                | Self::Sr2Mess
                | Self::Sr3Mess
                | Self::Sr4Mess
                | Self::Srcf1Mess
                | Self::Srcf2Mess
                | Self::Srcf3Mess
                | Self::SrcfSeal
                | Self::SrcfSealOrder
        )
    }

    /// Map supported mission actions to the legacy `Operation` enum used by
    /// `journal/targets.rs`.
    pub(super) fn as_operation(self) -> Option<super::Operation> {
        match self {
            Self::DownloadSoftware => Some(super::Operation::DownloadSoftware),
            Self::CompleteDisableExternalPower => {
                Some(super::Operation::CompleteDisableExternalPower)
            }
            Self::RepeaterMod => Some(super::Operation::RepeaterMod),
            _ => None,
        }
    }

    /// KO and EN reason why this action cannot be selected, if unsupported.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn unsupported_reason(self) -> Option<(&'static str, &'static str)> {
        (!self.is_supported()).then_some((
            "CRT에 이 단말기 명령의 동작이 아직 없습니다.",
            "This terminal command has no handler in CRT yet.",
        ))
    }
}

/// Every `computer_failure_type` variant from BN `src/computer.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ComputerFailure {
    Null,
    Alarm,
    Amigara,
    Damage,
    DestroyBlood,
    DestroyData,
    Manhacks,
    PumpExplode,
    PumpLeak,
    Secubots,
    Shutdown,
}

/// One saved menu option on a BN computer terminal, preserving its original
/// display name, action, and per-option security level.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ConsoleOption {
    /// Original display text from BN (`option.name`).
    pub(super) name: String,
    pub(super) action: ComputerAction,
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub(super) security: i32,
}

fn is_zero_i32(n: &i32) -> bool {
    *n == 0
}

impl ConsoleOption {
    /// Whether this option can be selected given the terminal's lock state.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn selectable(&self, console_locked: bool) -> bool {
        !console_locked && self.security == 0 && self.action.is_supported()
    }

    /// KO and EN reason why this option cannot be selected right now.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn disabled_reason(
        &self,
        console_locked: bool,
    ) -> Option<(&'static str, &'static str)> {
        if console_locked {
            return Some((
                "단말기가 보안 잠금 상태입니다.",
                "This terminal is locked by security.",
            ));
        }
        if self.security != 0 {
            return Some((
                "이 명령은 보안 권한이 필요합니다.",
                "This command requires security clearance.",
            ));
        }
        self.action.unsupported_reason()
    }
}
