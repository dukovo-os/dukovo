// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The two interfaces against models that keep to the profile's states,
//! with the ways real chips are slow and wrong, and the kernel's own
//! commands against a TPM that answers them.

use std::cell::RefCell;
use std::rc::Rc;
use std::vec;
use std::vec::Vec;

use super::command::*;
use super::crb::{self, Crb};
use super::tis::{self, Tis};
use super::*;

/// What the chip behind either interface does.
#[derive(Default)]
struct Chip {
    now_us: u64,
    /// How long a command runs.
    runs_us: u64,
    /// Whether a command never ends.
    hangs: bool,
    /// The answer to every command; without one the chip is [`Chip::tpm`].
    answer: Option<Vec<u8>>,
    /// Whether the TPM still wants Startup.
    not_started: bool,
    commands: Vec<Vec<u8>>,
    cancels: u32,
    /// What the host did that the profile forbids.
    violations: Vec<&'static str>,
}

fn answer(code: u32, body: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0x80, 0x01];
    bytes.extend_from_slice(&(10 + body.len() as u32).to_be_bytes());
    bytes.extend_from_slice(&code.to_be_bytes());
    bytes.extend_from_slice(body);
    bytes
}

/// An answer whose size field says `size`.
fn claiming(size: u32, len: usize) -> Vec<u8> {
    let mut bytes = answer(0, &vec![7; len - 10]);
    bytes[2..6].copy_from_slice(&size.to_be_bytes());
    bytes
}

impl Chip {
    /// A TPM that knows the kernel's commands.
    fn tpm(&mut self, command: &[u8]) -> Vec<u8> {
        if command == STARTUP_CLEAR {
            self.not_started = false;
            return answer(0, &[]);
        }
        if self.not_started {
            return answer(RC_INITIALIZE, &[]);
        }
        if command == GET_RANDOM_32 {
            let mut body = vec![0, 32];
            body.extend(1..=32u8);
            return answer(0, &body);
        }
        if command == GET_PROPERTIES {
            let mut body = vec![0, 0, 0, 0, 6];
            let properties = [(0x105u32, *b"INTC"), (0x10b, [1, 0x93, 0, 1]), (0x10c, [0; 4])];
            body.extend_from_slice(&3u32.to_be_bytes());
            for (property, value) in properties {
                body.extend_from_slice(&property.to_be_bytes());
                body.extend_from_slice(&value);
            }
            return answer(0, &body);
        }
        if command == SHUTDOWN_CLEAR {
            return answer(0, &[]);
        }
        // Any other command comes back as the answer's body.
        answer(0, command)
    }

    fn respond(&mut self, command: Vec<u8>) -> Vec<u8> {
        let response = match &self.answer {
            Some(bytes) => bytes.clone(),
            None => self.tpm(&command),
        };
        self.commands.push(command);
        response
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum State {
    #[default]
    Idle,
    Ready,
    Reception,
    Execution,
    Completion,
}

#[derive(Default)]
struct Fifo {
    chip: Chip,
    state: State,
    /// Whether the host holds the locality.
    locality: bool,
    command: Vec<u8>,
    response: Vec<u8>,
    read: usize,
    ends_us: u64,
    /// The burst count it gives when it gives one.
    burst: u16,
    /// For how long the burst count reads 0 after it is asked for anew.
    burst_zero_us: u64,
    burst_ready_us: u64,
    /// Bytes the FIFO gives before it has no more, however long the answer
    /// says it is.
    gives: Option<usize>,
    /// Damages the first reading of an answer's size field.
    garble_once: bool,
    retries: u32,
    /// The interface identifier.
    interface_id: u32,
    absent: bool,
    /// Stops expecting bytes after this many.
    takes: Option<usize>,
}

impl Fifo {
    fn expects(&self) -> bool {
        if self.takes.is_some_and(|takes| self.command.len() >= takes) {
            return false;
        }
        match self.command.get(2..6) {
            Some(size) => {
                self.command.len() < u32::from_be_bytes(size.try_into().unwrap()) as usize
            }
            None => true,
        }
    }

    fn settle(&mut self) {
        if self.state == State::Execution && !self.chip.hangs && self.chip.now_us >= self.ends_us {
            self.state = State::Completion;
        }
    }

    fn available(&self) -> usize {
        let end = self.gives.unwrap_or(usize::MAX).min(self.response.len());
        end.saturating_sub(self.read)
    }

    fn status(&mut self) -> u8 {
        self.settle();
        let flags = match self.state {
            State::Idle | State::Execution => 0,
            State::Ready => tis::STS_COMMAND_READY,
            State::Reception if self.expects() => tis::STS_EXPECT,
            State::Reception => 0,
            State::Completion if self.available() > 0 => tis::STS_DATA_AVAIL,
            State::Completion => 0,
        };
        tis::STS_VALID | flags
    }

    fn write_status(&mut self, value: u8) {
        match value {
            tis::STS_COMMAND_READY => {
                if self.state == State::Execution {
                    self.chip.cancels += 1;
                }
                self.state = if self.state == State::Idle { State::Ready } else { State::Idle };
                self.command.clear();
            }
            tis::STS_GO if self.state == State::Reception && !self.expects() => {
                let command = std::mem::take(&mut self.command);
                self.response = self.chip.respond(command);
                self.read = 0;
                self.ends_us = self.chip.now_us + self.chip.runs_us;
                self.state = State::Execution;
            }
            tis::STS_RESPONSE_RETRY if self.state == State::Completion => {
                self.read = 0;
                self.retries += 1;
            }
            _ => self.chip.violations.push("an STS write that means nothing here"),
        }
    }

    fn burst_count(&mut self) -> u16 {
        if self.burst_zero_us > 0 {
            if self.burst_ready_us == 0 {
                self.burst_ready_us = self.chip.now_us + self.burst_zero_us;
            }
            if self.chip.now_us < self.burst_ready_us {
                return 0;
            }
        }
        self.burst
    }
}

#[derive(Clone)]
struct FifoRegisters(Rc<RefCell<Fifo>>);

impl Registers for FifoRegisters {
    fn read8(&self, at: usize) -> u8 {
        let fifo = &mut *self.0.borrow_mut();
        if fifo.absent {
            return u8::MAX;
        }
        match at {
            tis::ACCESS if fifo.locality => tis::ACCESS_VALID | tis::ACCESS_ACTIVE_LOCALITY,
            tis::ACCESS => tis::ACCESS_VALID,
            tis::STS => fifo.status(),
            tis::DATA_FIFO => {
                if fifo.state != State::Completion || fifo.available() == 0 {
                    return u8::MAX;
                }
                let mut byte = fifo.response[fifo.read];
                if fifo.garble_once && fifo.read == 3 {
                    fifo.garble_once = false;
                    byte = 0xff;
                }
                fifo.read += 1;
                byte
            }
            _ => 0,
        }
    }

    fn read32(&self, at: usize) -> u32 {
        let fifo = &mut *self.0.borrow_mut();
        match at {
            tis::STS => u32::from(fifo.status()) | u32::from(fifo.burst_count()) << 8,
            tis::INTERFACE_ID => fifo.interface_id,
            _ => 0,
        }
    }

    fn write8(&self, at: usize, value: u8) {
        let fifo = &mut *self.0.borrow_mut();
        match at {
            tis::ACCESS if value == tis::ACCESS_REQUEST_USE => fifo.locality = true,
            tis::ACCESS => fifo.locality = false,
            _ if !fifo.locality => fifo.chip.violations.push("a write without the locality"),
            tis::STS => fifo.write_status(value),
            tis::DATA_FIFO => {
                let fits = matches!(fifo.state, State::Ready | State::Reception) && fifo.expects();
                if fits {
                    fifo.state = State::Reception;
                    fifo.command.push(value);
                } else if fifo.takes.is_none() {
                    fifo.chip.violations.push("a byte the chip did not expect");
                }
            }
            _ => fifo.chip.violations.push("a write to no register"),
        }
    }

    fn write32(&self, _at: usize, _value: u32) {
        self.0.borrow_mut().chip.violations.push("a 32-bit write to the FIFO interface");
    }

    fn now_us(&self) -> u64 {
        self.0.borrow().chip.now_us
    }

    fn wait_us(&self, us: u64) {
        self.0.borrow_mut().chip.now_us += us;
    }
}

fn fifo() -> (Rc<RefCell<Fifo>>, Tis<FifoRegisters>) {
    let model = Rc::new(RefCell::new(Fifo { burst: 8, ..Fifo::default() }));
    (model.clone(), Tis::new(FifoRegisters(model)))
}

const COMMAND: &str = "a command the model echoes";

/// A command of `len` bytes that the model echoes.
fn echo(len: usize) -> Vec<u8> {
    let mut bytes =
        answer(0x2000_0000, &COMMAND.bytes().cycle().take(len - 10).collect::<Vec<_>>());
    bytes[2..6].copy_from_slice(&(len as u32).to_be_bytes());
    bytes
}

/// Sends `command` and returns the answer.
fn exchange(tpm: &mut impl Transport, command: &[u8]) -> Result<Vec<u8>, Error> {
    let mut buffer = [0; BUFFER_SIZE];
    buffer[..command.len()].copy_from_slice(command);
    let len = tpm.transmit(&mut buffer, command.len())?;
    Ok(buffer[..len].to_vec())
}

fn idle_and_released(model: &Rc<RefCell<Fifo>>) {
    let model = model.borrow();
    assert!(!model.locality, "the locality is held");
    assert_eq!(model.state, State::Idle);
    assert_eq!(model.chip.violations, Vec::<&str>::new());
}

#[test]
fn the_fifo_passes_a_command_in_bursts() {
    for (len, burst) in [(10, 1), (300, 8), (300, 0xffff), (BUFFER_SIZE - 10, 63)] {
        let (model, mut tpm) = fifo();
        model.borrow_mut().burst = burst;
        let command = echo(len);
        assert_eq!(exchange(&mut tpm, &command).unwrap(), answer(0, &command), "{len} by {burst}");
        idle_and_released(&model);
    }
}

#[test]
fn the_fifo_waits_for_a_slow_chip() {
    let (model, mut tpm) = fifo();
    {
        let mut model = model.borrow_mut();
        model.burst_zero_us = 300_000;
        model.chip.runs_us = 90_000_000;
        // The firmware left the locality held and the chip ready.
        model.locality = true;
        model.state = State::Ready;
    }
    assert!(exchange(&mut tpm, &echo(20)).is_ok());
    assert!(model.borrow().chip.now_us >= 90_000_000);
    idle_and_released(&model);
}

#[test]
fn the_fifo_takes_over_a_chip_left_with_an_answer() {
    let (model, mut tpm) = fifo();
    model.borrow_mut().state = State::Completion;
    assert!(exchange(&mut tpm, &echo(20)).is_ok());
    idle_and_released(&model);
}

#[test]
fn the_fifo_gives_up_on_a_burst_count_that_stays_0() {
    let (model, mut tpm) = fifo();
    model.borrow_mut().burst = 0;
    assert_eq!(exchange(&mut tpm, &echo(20)), Err(Error::TimedOut));
    assert!(model.borrow().chip.commands.is_empty());
    idle_and_released(&model);
}

#[test]
fn the_fifo_cancels_a_command_that_never_ends() {
    let (model, mut tpm) = fifo();
    model.borrow_mut().chip.hangs = true;
    assert_eq!(exchange(&mut tpm, &echo(20)), Err(Error::TimedOut));
    assert!(model.borrow().chip.now_us >= COMMAND_TIMEOUT_US);
    assert_eq!(model.borrow().chip.cancels, 1);
    idle_and_released(&model);
}

#[test]
fn no_chip_answers_the_fifo() {
    let (model, mut tpm) = fifo();
    model.borrow_mut().absent = true;
    assert_eq!(exchange(&mut tpm, &echo(20)), Err(Error::NoDevice));
    assert!(model.borrow().chip.commands.is_empty());
}

#[test]
fn the_fifo_reads_a_damaged_answer_again() {
    let (model, mut tpm) = fifo();
    model.borrow_mut().garble_once = true;
    let command = echo(30);
    assert_eq!(exchange(&mut tpm, &command).unwrap(), answer(0, &command));
    assert_eq!(model.borrow().retries, 1);
    idle_and_released(&model);
}

#[test]
fn the_fifo_trusts_no_size_field() {
    // Under a header, over the buffer, all ones, and under and over what the
    // chip sends.
    let cases = [
        (claiming(0, 20), Error::BadAnswer),
        (claiming(9, 20), Error::BadAnswer),
        (claiming(BUFFER_SIZE as u32 + 1, 20), Error::BadAnswer),
        (claiming(u32::MAX, 20), Error::BadAnswer),
        (claiming(16, 20), Error::BadAnswer),
        (claiming(40, 20), Error::ShortAnswer),
        (claiming(20, 20)[..6].to_vec(), Error::ShortAnswer),
    ];
    for (bytes, error) in cases {
        let (model, mut tpm) = fifo();
        model.borrow_mut().chip.answer = Some(bytes.clone());
        assert_eq!(exchange(&mut tpm, &echo(20)), Err(error), "{bytes:?}");
        assert_eq!(model.borrow().retries, 1);
        idle_and_released(&model);
    }
}

#[test]
fn the_fifo_notices_a_chip_that_stops_taking_a_command() {
    let (model, mut tpm) = fifo();
    model.borrow_mut().takes = Some(12);
    assert_eq!(exchange(&mut tpm, &echo(40)), Err(Error::NotTaken));
    assert!(model.borrow().chip.commands.is_empty());
    assert!(!model.borrow().locality);
}

#[test]
fn commands_that_cannot_be_are_refused() {
    let (model, mut tpm) = fifo();
    let mut buffer = [0; 64];
    assert_eq!(tpm.transmit(&mut buffer, 9), Err(Error::BadCommand));
    assert_eq!(tpm.transmit(&mut buffer, 65), Err(Error::BadCommand));
    assert!(model.borrow().chip.commands.is_empty());
}

#[test]
fn the_interface_identifier_tells_crb_from_fifo() {
    let (model, _) = fifo();
    for (id, crb) in [(0, false), (1, true), (0x4011, true), (0xf, false), (u32::MAX, false)] {
        model.borrow_mut().interface_id = id;
        assert_eq!(tis::is_crb(&FifoRegisters(model.clone())), crb, "{id:#x}");
    }
}

const BUFFER_ADDRESS: u64 = 0xfed4_0080;

#[derive(Default)]
struct Response {
    chip: Chip,
    locality: bool,
    idle: bool,
    request: u32,
    /// When the pending request is done.
    request_done_us: u64,
    request_us: u64,
    /// Whether requests are never done.
    stuck: bool,
    start: u32,
    cancel: u32,
    status: u32,
    ends_us: u64,
    /// The one buffer of both the command and the answer.
    buffer: Vec<u8>,
    size: u32,
    /// Whether only an ACPI method makes the chip see its start register.
    wants_acpi: bool,
    acpi_fails: bool,
    noticed: bool,
    acpi_starts: u32,
}

impl Response {
    fn settle(&mut self) {
        if self.request != 0 && !self.stuck && self.chip.now_us >= self.request_done_us {
            self.idle = self.request == crb::REQUEST_GO_IDLE;
            self.request = 0;
        }
        if self.start == 0 || !self.noticed {
            return;
        }
        if self.cancel == 1 {
            self.start = 0;
            self.chip.cancels += 1;
        } else if !self.chip.hangs && self.chip.now_us >= self.ends_us {
            self.start = 0;
        }
    }

    fn run(&mut self) {
        let size = u32::from_be_bytes(self.buffer[2..6].try_into().unwrap()) as usize;
        let command = self.buffer[..size].to_vec();
        let response = self.chip.respond(command);
        self.buffer[..response.len()].copy_from_slice(&response);
        self.ends_us = self.chip.now_us + self.chip.runs_us;
        self.noticed = true;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Area {
    Control,
    Locality,
    Buffer,
}

#[derive(Clone)]
struct Window(Rc<RefCell<Response>>, Area);

impl Registers for Window {
    fn read8(&self, at: usize) -> u8 {
        assert!(self.1 == Area::Buffer);
        self.0.borrow().buffer[at]
    }

    fn read32(&self, at: usize) -> u32 {
        assert!(at.is_multiple_of(4));
        let model = &mut *self.0.borrow_mut();
        model.settle();
        match (self.1, at) {
            (Area::Buffer, _) => u32::from_le_bytes(model.buffer[at..at + 4].try_into().unwrap()),
            (Area::Locality, crb::LOC_STATE) => {
                crb::LOC_STATE_VALID | if model.locality { crb::LOC_STATE_ASSIGNED } else { 0 }
            }
            (Area::Control, crb::REQUEST) => model.request,
            (Area::Control, crb::STATUS) => model.status,
            (Area::Control, crb::START) => model.start,
            (Area::Control, crb::COMMAND_SIZE | crb::RESPONSE_SIZE) => model.size,
            (Area::Control, crb::COMMAND_ADDRESS | crb::RESPONSE_ADDRESS) => BUFFER_ADDRESS as u32,
            _ => 0,
        }
    }

    fn write8(&self, at: usize, value: u8) {
        assert!(self.1 == Area::Buffer);
        self.0.borrow_mut().buffer[at] = value;
    }

    fn write32(&self, at: usize, value: u32) {
        assert!(at.is_multiple_of(4));
        let model = &mut *self.0.borrow_mut();
        model.settle();
        match (self.1, at) {
            (Area::Buffer, _) => model.buffer[at..at + 4].copy_from_slice(&value.to_le_bytes()),
            (Area::Locality, crb::LOC_CTRL) => model.locality = value == crb::LOC_REQUEST,
            (Area::Control, crb::REQUEST) => {
                model.request = value;
                model.request_done_us = model.chip.now_us + model.request_us;
            }
            (Area::Control, crb::CANCEL) => model.cancel = value,
            (Area::Control, crb::START) => {
                if model.idle {
                    model.chip.violations.push("a start while idle");
                }
                model.start = value;
                model.noticed = false;
                if !model.wants_acpi {
                    model.run();
                }
            }
            _ => model.chip.violations.push("a write to no register"),
        }
    }

    fn now_us(&self) -> u64 {
        self.0.borrow().chip.now_us
    }

    fn wait_us(&self, us: u64) {
        self.0.borrow_mut().chip.now_us += us;
    }

    fn acpi_start(&self) -> bool {
        let model = &mut *self.0.borrow_mut();
        model.acpi_starts += 1;
        if model.acpi_fails {
            return false;
        }
        if model.start == 1 && model.cancel == 0 {
            model.run();
        }
        true
    }
}

fn response(acpi: bool, locality: bool) -> (Rc<RefCell<Response>>, Crb<Window>) {
    let model = Rc::new(RefCell::new(Response {
        buffer: vec![0; BUFFER_SIZE],
        size: 0x800,
        idle: !acpi,
        wants_acpi: acpi,
        ..Response::default()
    }));
    let window = |area| Window(model.clone(), area);
    let buffers = crb::buffers(&window(Area::Control)).unwrap();
    let windows = crb::Windows {
        control: window(Area::Control),
        locality: locality.then(|| window(Area::Locality)),
        command: window(Area::Buffer),
        response: window(Area::Buffer),
    };
    (model.clone(), Crb::new(windows, buffers, acpi))
}

fn crb_released(model: &Rc<RefCell<Response>>) {
    let mut model = model.borrow_mut();
    model.chip.now_us += model.request_us;
    model.settle();
    assert!(!model.locality, "the locality is held");
    assert!(model.idle || model.wants_acpi, "the chip is not idle");
    assert_eq!((model.start, model.cancel), (0, 0));
    assert_eq!(model.chip.violations, Vec::<&str>::new());
}

#[test]
fn a_command_buffer_takes_a_command() {
    // Each way a chip is started: plain, without locality registers (a
    // firmware TPM), and by an ACPI method.
    for (acpi, locality) in [(false, true), (false, false), (true, false), (true, true)] {
        let (model, mut tpm) = response(acpi, locality);
        model.borrow_mut().request_us = 100_000;
        model.borrow_mut().chip.runs_us = 5_000_000;
        for len in [10, 13, 1001] {
            let command = echo(len);
            assert_eq!(exchange(&mut tpm, &command).unwrap(), answer(0, &command), "{len}");
        }
        assert_eq!(model.borrow().acpi_starts, if acpi { 3 } else { 0 });
        crb_released(&model);
    }
}

#[test]
fn a_command_buffer_cancels_a_command_that_never_ends() {
    for acpi in [false, true] {
        let (model, mut tpm) = response(acpi, true);
        model.borrow_mut().chip.hangs = true;
        assert_eq!(exchange(&mut tpm, &echo(20)), Err(Error::TimedOut));
        assert!(model.borrow().chip.now_us >= COMMAND_TIMEOUT_US);
        assert_eq!(model.borrow().chip.cancels, 1);
        crb_released(&model);
    }
}

#[test]
fn a_command_buffer_that_is_never_ready_is_given_up_on() {
    let (model, mut tpm) = response(false, true);
    model.borrow_mut().stuck = true;
    assert_eq!(exchange(&mut tpm, &echo(20)), Err(Error::TimedOut));
    assert!(model.borrow().chip.commands.is_empty());
    assert!(!model.borrow().locality);
}

#[test]
fn a_command_buffer_says_how_it_failed() {
    let (model, mut tpm) = response(true, false);
    model.borrow_mut().acpi_fails = true;
    assert_eq!(exchange(&mut tpm, &echo(20)), Err(Error::NotStarted));

    let (model, mut tpm) = response(false, true);
    model.borrow_mut().status = crb::STATUS_ERROR;
    assert_eq!(exchange(&mut tpm, &echo(20)), Err(Error::Failed));
    crb_released(&model);
}

#[test]
fn a_command_buffer_trusts_no_size_field() {
    for size in [0, 9, 0x801, u32::MAX] {
        let (model, mut tpm) = response(false, true);
        model.borrow_mut().chip.answer = Some(claiming(size, 20));
        assert_eq!(exchange(&mut tpm, &echo(20)), Err(Error::BadAnswer), "{size}");
        crb_released(&model);
    }
    // A command longer than the chip's buffer is not written into it.
    let (model, mut tpm) = response(false, true);
    assert_eq!(exchange(&mut tpm, &echo(0x801)), Err(Error::BadCommand));
    assert!(model.borrow().chip.commands.is_empty());
}

#[test]
fn buffers_a_command_cannot_be_in_are_refused() {
    let (model, _) = response(false, false);
    let control = Window(model.clone(), Area::Control);
    for (size, usable) in [(0, false), (9, false), (10, true), (u32::MAX, true)] {
        model.borrow_mut().size = size;
        let read = crb::buffers(&control);
        assert_eq!(read.is_ok(), usable, "{size}");
        if let Ok(buffers) = read {
            assert_eq!(buffers.command, BUFFER_ADDRESS);
            assert!(buffers.response_len <= BUFFER_SIZE);
        }
    }
}

#[test]
fn the_kernel_starts_a_tpm_the_firmware_did_not() {
    let (model, mut tpm) = fifo();
    model.borrow_mut().chip.not_started = true;
    let mut buffer = [0; BUFFER_SIZE];
    let mut bytes = [0; 32];
    assert_eq!(random(&mut tpm, &mut buffer, &mut bytes), Ok(32));
    assert_eq!(bytes[..3], [1, 2, 3]);
    let sent = model.borrow().chip.commands.clone();
    assert_eq!(sent, [GET_RANDOM_32, STARTUP_CLEAR, GET_RANDOM_32]);

    let read = properties(&mut tpm, &mut buffer).unwrap();
    assert_eq!(&read.manufacturer, b"INTC");
    assert_eq!(read.firmware, [403, 1, 0, 0]);
    assert!(send(&mut tpm, &mut buffer, &SHUTDOWN_CLEAR).is_ok());
    idle_and_released(&model);
}

#[test]
fn the_kernel_reads_its_answers_with_care() {
    let cases = [
        // A TPM 1.2's answer to a 2.0 command: TPM_BADTAG.
        (vec![0, 0xc4, 0, 0, 0, 10, 0, 0, 0, 0x1e], Error::Version12),
        (answer(0x101, &[]), Error::Refused(0x101)),
        // More random bytes than asked for, and fewer than they say.
        (answer(0, &[0, 33, 0]), Error::BadAnswer),
        (answer(0, &[0, 32, 1, 2]), Error::BadAnswer),
        (answer(0, &[0]), Error::BadAnswer),
        (vec![0x12, 0x34, 0, 0, 0, 10, 0, 0, 0, 0], Error::BadAnswer),
    ];
    for (bytes, error) in cases {
        let (model, mut tpm) = response(false, true);
        model.borrow_mut().chip.answer = Some(bytes.clone());
        let mut buffer = [0; BUFFER_SIZE];
        assert_eq!(random(&mut tpm, &mut buffer, &mut [0; 32]), Err(error), "{bytes:?}");
    }
}

#[test]
fn properties_with_a_wrong_count_are_read_as_far_as_they_go() {
    let (model, mut tpm) = response(false, true);
    let mut body = vec![0, 0, 0, 0, 6];
    body.extend_from_slice(&u32::MAX.to_be_bytes());
    body.extend_from_slice(&0x105u32.to_be_bytes());
    body.extend_from_slice(b"AMD\0\0\0");
    model.borrow_mut().chip.answer = Some(answer(0, &body));
    let read = properties(&mut tpm, &mut [0; BUFFER_SIZE]).unwrap();
    assert_eq!(&read.manufacturer, b"AMD\0");
    assert_eq!(read.firmware, [0; 4]);
}
