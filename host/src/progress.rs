use std::time::Duration;

use crate::board::State;
use crate::dfu::{erase_time, write_time};
use crate::flashing::{DRIVE_SETTLE, Step, Work};
use crate::protocol::Loader;

// `RESTART` and `START` are the times a Super52840 took.
const RESTART: Duration = Duration::from_secs(1);
const START: Duration = Duration::from_millis(1900);
const CHECK: Duration = Duration::from_secs(1);
const NORDIC_BYTES_PER_S: usize = 25_000;
/// What the release installer takes.
const CONVERT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Open,
    Drive,
    Bootloader,
    BootloaderBack,
    Erase,
    Write,
    End,
}

struct Expected {
    stage: Stage,
    doing: &'static str,
    takes: Duration,
}

struct Sent {
    first: usize,
    done: usize,
    total: usize,
    reported: Duration,
}

/// What a run is doing and how long it has left, from the times its stages are expected to take
/// and, once a tenth of the image is sent, from the speed of the upload. Times count from the
/// run's start.
pub struct Timeline {
    stages: Vec<Expected>,
    at: usize,
    entered: Duration,
    sent: Option<Sent>,
    drive_expected: bool,
    /// A stage's overrun must not move `percent`, even after the run has left that stage.
    late: Duration,
    percent: u8,
}

pub struct Shown {
    pub percent: u8,
    pub doing: &'static str,
    pub left: Duration,
}

impl Timeline {
    pub fn new(work: &Work) -> Timeline {
        let stage = |stage, doing, takes| Expected {
            stage,
            doing,
            takes,
        };
        let open = |from: State| match from {
            State::Dongle | State::Factory => {
                stage(Stage::Open, "Restarting into the bootloader", RESTART)
            }
            State::Bootloader => stage(Stage::Open, "Checking the board", CHECK),
        };
        let write = |loader, len| match loader {
            Loader::Adafruit => write_time(len),
            Loader::Nordic => Duration::from_secs_f64(len as f64 / NORDIC_BYTES_PER_S as f64),
        };
        let drive_expected = matches!(
            work,
            Work::Flash {
                from: State::Bootloader,
                loader: Loader::Adafruit,
                ..
            }
        );
        let mut stages = Vec::new();
        match work {
            Work::Flash {
                from,
                loader,
                firmware,
                bootloader,
            } => {
                let opening = open(*from);
                let doing = opening.doing;
                stages.push(opening);
                let settling = if drive_expected {
                    DRIVE_SETTLE
                } else {
                    Duration::ZERO
                };
                let before_firmware = if bootloader.is_none() {
                    settling
                } else {
                    Duration::ZERO
                };
                stages.push(stage(Stage::Drive, doing, before_firmware));
                if let Some(len) = *bootloader {
                    let doing = "Installing the bootloader";
                    let takes = settling + erase_time(len) + write_time(len) + RESTART;
                    stages.push(stage(Stage::Bootloader, doing, takes));
                    stages.push(stage(Stage::BootloaderBack, doing, DRIVE_SETTLE));
                }
                if *loader == Loader::Adafruit {
                    let takes = erase_time(*firmware);
                    stages.push(stage(Stage::Erase, "Erasing the old firmware", takes));
                }
                let takes = write(*loader, *firmware);
                stages.push(stage(Stage::Write, "Writing the firmware", takes));
                stages.push(stage(Stage::End, "Waiting for the board to start", START));
            }
            Work::Convert { from, installer } => {
                stages.push(open(*from));
                let takes = write(Loader::Nordic, *installer);
                stages.push(stage(Stage::Write, "Writing the installer", takes));
                stages.push(stage(Stage::End, "Converting the bootloader", CONVERT));
            }
        }
        Timeline {
            stages,
            at: 0,
            entered: Duration::ZERO,
            sent: None,
            drive_expected,
            late: Duration::ZERO,
            percent: 0,
        }
    }

    pub fn step(&mut self, step: &Step, now: Duration) {
        match (step, self.stages[self.at].stage) {
            (Step::InstallingBootloader { .. }, _) => self.enter(Stage::Bootloader, now),
            (Step::BootloaderInstalled { .. }, _) => self.enter(Stage::BootloaderBack, now),
            (Step::DriveSettling, Stage::Bootloader) => {
                if !self.drive_expected {
                    self.stages[self.at].takes += DRIVE_SETTLE;
                }
            }
            (Step::DriveSettling, Stage::BootloaderBack) => {}
            (Step::DriveSettling, _) => {
                self.enter(Stage::Drive, now);
                self.stages[self.at].takes = DRIVE_SETTLE;
            }
            (Step::Erasing | Step::Uploading { .. } | Step::UploadDone, Stage::Bootloader) => {}
            (Step::Erasing, _) => self.enter(Stage::Erase, now),
            (Step::Uploading { done, total }, _) => {
                self.enter(Stage::Write, now);
                self.sent = Some(Sent {
                    first: self.sent.as_ref().map_or(*done, |s| s.first),
                    done: *done,
                    total: *total,
                    reported: now,
                });
            }
            (Step::UploadDone | Step::Converting, _) => self.enter(Stage::End, now),
            (Step::Found | Step::RestartedAs { .. }, _) => {}
            (Step::UploadingAgain, _) => {
                self.enter(Stage::Open, now);
                for stage in &mut self.stages {
                    if matches!(stage.stage, Stage::Bootloader | Stage::BootloaderBack) {
                        stage.takes = Duration::ZERO;
                    }
                }
            }
        }
    }

    fn enter(&mut self, stage: Stage, now: Duration) {
        if self.stages[self.at].stage == stage {
            return;
        }
        if let Some(at) = self.stages.iter().position(|s| s.stage == stage) {
            self.late += now.saturating_sub(self.due());
            self.at = at;
            self.entered = now;
            self.sent = None;
        }
    }

    fn due(&self) -> Duration {
        match &self.sent {
            Some(s) if s.done * 10 >= s.total && s.done > s.first => {
                let to_come = s.total.saturating_sub(s.done) as f64 / (s.done - s.first) as f64;
                s.reported + (s.reported - self.entered).mul_f64(to_come)
            }
            _ => self.entered + self.stages[self.at].takes,
        }
    }

    pub fn at(&mut self, now: Duration) -> Shown {
        let due = self.due();
        let later: Duration = self.stages[self.at + 1..].iter().map(|s| s.takes).sum();
        let left = due.saturating_sub(now) + later;
        let on_time = now.saturating_sub(self.late + now.saturating_sub(due));
        let whole = (on_time + left).as_secs_f64();
        if whole > 0.0 {
            let percent = (on_time.as_secs_f64() / whole * 100.0) as u8;
            self.percent = self.percent.max(percent.min(99));
        }
        Shown {
            percent: self.percent,
            doing: self.stages[self.at].doing,
            left,
        }
    }
}

pub const REDRAW: Duration = Duration::from_millis(100);

/// `work` can block for seconds between steps, so `report` also gets `None` whenever `REDRAW`
/// passes without one.
pub fn on_thread<R: Send>(
    work: impl FnOnce(&mut dyn FnMut(Step)) -> R + Send,
    report: &mut dyn FnMut(Option<Step>),
) -> R {
    use std::sync::mpsc::{RecvTimeoutError, channel};
    std::thread::scope(|scope| {
        let (steps, reported) = channel();
        let worker = scope.spawn(move || {
            work(&mut |step| {
                let _ = steps.send(step);
            })
        });
        loop {
            match reported.recv_timeout(REDRAW) {
                Ok(step) => report(Some(step)),
                Err(RecvTimeoutError::Timeout) => report(None),
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        worker
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

pub fn left_text(left: Duration) -> String {
    match left.as_secs_f64().round() as u64 {
        0 => "almost done".into(),
        secs => format!("about {secs} s left"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRMWARE: usize = 270_000;

    fn secs(s: f64) -> Duration {
        Duration::from_secs_f64(s)
    }

    fn flash(bootloader: Option<usize>) -> Timeline {
        Timeline::new(&Work::Flash {
            from: State::Dongle,
            loader: Loader::Adafruit,
            firmware: FIRMWARE,
            bootloader,
        })
    }

    fn sent(done: usize) -> Step {
        Step::Uploading { done, total: 100 }
    }

    #[test]
    fn the_bar_moves_before_the_upload_starts() {
        let mut t = flash(None);
        assert_eq!(t.at(Duration::ZERO).percent, 0);
        assert_eq!(t.at(Duration::ZERO).doing, "Restarting into the bootloader");
        assert!(t.at(secs(1.0)).percent > 0);
    }

    #[test]
    fn the_time_left_counts_down_through_the_erase() {
        let mut t = flash(None);
        t.step(&Step::Erasing, secs(2.0));
        let left = t.at(secs(2.0)).left;
        let shown = t.at(secs(3.0));
        assert_eq!(shown.left, left - secs(1.0));
        assert_eq!(shown.doing, "Erasing the old firmware");
    }

    #[test]
    fn a_slow_upload_raises_the_time_left() {
        let mut t = flash(None);
        t.step(&Step::Erasing, secs(2.0));
        t.step(&sent(0), secs(8.0));
        let before = t.at(secs(8.0)).left;
        t.step(&sent(50), secs(48.0));
        t.step(&Step::UploadDone, secs(48.0));
        let after_upload = t.at(secs(48.0)).left;
        let mut t = flash(None);
        t.step(&sent(0), secs(8.0));
        t.step(&sent(50), secs(48.0));
        assert_eq!(t.at(secs(48.0)).left, secs(40.0) + after_upload);
        assert_eq!(t.at(secs(49.0)).left, secs(39.0) + after_upload);
        assert!(t.at(secs(48.0)).left > before);
    }

    #[test]
    fn the_first_report_of_a_short_upload_keeps_the_expected_time() {
        let mut t = flash(None);
        t.step(&Step::Uploading { done: 1, total: 5 }, secs(8.0));
        assert!(t.at(secs(8.0)).left > secs(5.0));
    }

    #[test]
    fn the_bar_never_goes_back_when_the_upload_starts_over() {
        let mut t = flash(None);
        t.step(&Step::Erasing, secs(2.0));
        let before = t.at(secs(8.0));
        t.step(&Step::UploadingAgain, secs(8.0));
        let after = t.at(secs(8.0));
        assert_eq!(after.percent, before.percent);
        assert!(after.left > before.left);
        assert_eq!(after.doing, "Restarting into the bootloader");
        t.step(&Step::Erasing, secs(10.0));
        assert_eq!(t.at(secs(10.0)).doing, "Erasing the old firmware");
    }

    #[test]
    fn a_step_that_runs_long_holds_at_what_follows_it() {
        let mut t = flash(None);
        let due = t.at(RESTART).percent;
        let late = t.at(secs(60.0)).left;
        assert_eq!(t.at(secs(60.0)).percent, due);
        assert_eq!(t.at(secs(70.0)).left, late);
        t.step(&Step::Erasing, secs(70.0));
        assert_eq!(t.at(secs(70.0)).left, late);
        assert_eq!(t.at(secs(70.0)).percent, due);
        assert!(t.at(secs(73.0)).percent > due);
        assert!(late > Duration::ZERO);
    }

    #[test]
    fn the_last_step_running_long_reads_almost_done() {
        let mut t = flash(None);
        t.step(&Step::UploadDone, secs(17.0));
        let shown = t.at(secs(60.0));
        assert_eq!(shown.percent, 99);
        assert_eq!(shown.doing, "Waiting for the board to start");
        assert_eq!(left_text(shown.left), "almost done");
    }

    #[test]
    fn a_bootloader_update_counts_both_uploads() {
        let alone = flash(None).at(Duration::ZERO).left;
        let mut t = flash(Some(40_000));
        assert!(t.at(Duration::ZERO).left > alone);
        let tag = || "0.11.0-spare.1".to_string();
        t.step(&Step::InstallingBootloader { tag: tag() }, secs(2.0));
        for step in [
            Step::Erasing,
            sent(100),
            Step::UploadDone,
            Step::BootloaderInstalled { tag: tag() },
        ] {
            t.step(&step, secs(3.0));
            assert_eq!(t.at(secs(3.0)).doing, "Installing the bootloader");
        }
        t.step(&Step::Erasing, secs(9.0));
        assert_eq!(t.at(secs(9.0)).doing, "Erasing the old firmware");
        t.step(&sent(1), secs(15.0));
        assert_eq!(t.at(secs(15.0)).doing, "Writing the firmware");
    }

    #[test]
    fn the_first_estimate_is_what_a_super52840_took() {
        let mut t = Timeline::new(&Work::Flash {
            from: State::Dongle,
            loader: Loader::Adafruit,
            firmware: 275_200,
            bootloader: Some(40_960),
        });
        let left = t.at(Duration::ZERO).left.as_secs_f64();
        assert!((left - 25.76).abs() < 0.5, "{left}");
    }

    #[test]
    fn a_drive_that_shows_after_a_restart_adds_its_wait() {
        let mut t = flash(None);
        let before = t.at(RESTART).left;
        t.step(&Step::DriveSettling, RESTART);
        let shown = t.at(RESTART);
        assert_eq!(shown.left, before + DRIVE_SETTLE);
        assert_eq!(shown.doing, "Restarting into the bootloader");
        t.step(&Step::Erasing, RESTART + DRIVE_SETTLE);
        assert_eq!(t.at(RESTART + DRIVE_SETTLE).left, before);
    }

    #[test]
    fn a_setup_from_the_bootloader_expects_its_drives_wait_where_it_falls() {
        for bootloader in [None, Some(40_960)] {
            let mut t = Timeline::new(&Work::Flash {
                from: State::Bootloader,
                loader: Loader::Adafruit,
                firmware: FIRMWARE,
                bootloader,
            });
            let start = t.at(CHECK).left;
            if bootloader.is_some() {
                let tag = "0.11.0-spare.1".into();
                t.step(&Step::InstallingBootloader { tag }, CHECK);
                assert_eq!(t.at(CHECK).left, start);
            }
            t.step(&Step::DriveSettling, CHECK);
            assert_eq!(t.at(CHECK).left, start);
            assert_eq!(t.at(CHECK + DRIVE_SETTLE).left, start - DRIVE_SETTLE);
        }
    }

    #[test]
    fn a_second_upload_does_not_count_the_bootloader_installed_before_it() {
        let mut t = flash(Some(40_960));
        let tag = "0.11.0-spare.1".into();
        t.step(&Step::BootloaderInstalled { tag }, secs(5.0));
        t.step(&Step::Erasing, secs(8.0));
        t.step(&Step::UploadingAgain, secs(9.0));
        assert_eq!(t.at(secs(9.0)).left, flash(None).at(Duration::ZERO).left);
    }

    #[test]
    fn an_upload_is_timed_from_its_first_report() {
        let sent = |done| Step::Uploading { done, total: 11 };
        let mut t = Timeline::new(&Work::Convert {
            from: State::Bootloader,
            installer: 190_000,
        });
        t.step(&sent(1), secs(2.0));
        t.step(&sent(3), secs(4.0));
        assert_eq!(t.at(secs(4.0)).left, secs(8.0) + CONVERT);
    }

    #[test]
    fn a_conversion_ends_in_converting() {
        let mut t = Timeline::new(&Work::Convert {
            from: State::Bootloader,
            installer: 190_000,
        });
        assert_eq!(t.at(Duration::ZERO).doing, "Checking the board");
        t.step(&sent(1), secs(1.0));
        assert_eq!(t.at(secs(1.0)).doing, "Writing the installer");
        t.step(&Step::UploadDone, secs(9.0));
        t.step(&Step::Converting, secs(9.0));
        let shown = t.at(secs(9.0));
        assert_eq!(shown.doing, "Converting the bootloader");
        assert_eq!(shown.left, secs(20.0));
    }

    #[test]
    fn the_time_left_reads_in_whole_seconds() {
        assert_eq!(left_text(secs(9.6)), "about 10 s left");
        assert_eq!(left_text(secs(0.6)), "about 1 s left");
        assert_eq!(left_text(Duration::ZERO), "almost done");
    }

    #[test]
    fn steps_arrive_in_order_with_redraws_between() {
        let caller = std::thread::current().id();
        let mut seen = Vec::new();
        let ended = on_thread(
            |report| {
                report(Step::Erasing);
                std::thread::sleep(REDRAW * 3);
                report(Step::UploadDone);
                7
            },
            &mut |step| {
                assert_eq!(std::thread::current().id(), caller);
                seen.push(match step {
                    None => "redraw",
                    Some(Step::Erasing) => "erasing",
                    Some(_) => "done",
                });
            },
        );
        assert_eq!(ended, 7);
        seen.dedup();
        assert_eq!(seen, ["erasing", "redraw", "done"]);
    }

    #[test]
    fn an_error_from_the_flash_thread_is_returned() {
        let result: anyhow::Result<()> =
            on_thread(|_| anyhow::bail!("the upload broke off"), &mut |_| ());
        assert_eq!(result.unwrap_err().to_string(), "the upload broke off");
    }

    #[test]
    #[should_panic(expected = "boom")]
    fn a_panic_on_the_flash_thread_reaches_the_caller() {
        on_thread(|_| panic!("boom"), &mut |_| ())
    }
}
