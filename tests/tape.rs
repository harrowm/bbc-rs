//! Cassette loading: build a `.uef` of a tiny BASIC program in the BBC's own tape format and load it.
mod common;
use common::*;

fn crc16(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &b in bytes {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// One tape block (sync, header, CRC, data, CRC).
fn block(name: &str, load: u32, exec: u32, number: u16, data: &[u8], last: bool) -> Vec<u8> {
    let mut header = name.as_bytes().to_vec();
    header.push(0);
    header.extend(load.to_le_bytes());
    header.extend(exec.to_le_bytes());
    header.extend(number.to_le_bytes());
    header.extend((data.len() as u16).to_le_bytes());
    header.push(if last { 0x80 } else { 0 });
    header.extend([0u8; 4]);
    let mut out = vec![0x2A];
    out.extend(&header);
    out.extend(crc16(&header).to_be_bytes());
    out.extend(data);
    out.extend(crc16(data).to_be_bytes());
    out
}

fn chunk(id: u16, body: &[u8]) -> Vec<u8> {
    let mut v = id.to_le_bytes().to_vec();
    v.extend((body.len() as u32).to_le_bytes());
    v.extend(body);
    v
}

/// `10 PRINT "FROM TAPE"` in tokenised form.
fn basic_program() -> Vec<u8> {
    let mut line = vec![0x0D, 0x00, 0x0A, 0x00, 0xF1, 0x20, 0x22];
    line.extend(b"FROM TAPE");
    line.push(0x22);
    // The length byte counts the whole line, from the 0x0D that starts it; the next line's 0x0D
    // (or the final 0x0D 0xFF) ends this one.
    line[3] = line.len() as u8;
    let mut program = line;
    program.extend([0x0D, 0xFF]);
    program
}

fn uef_with_program() -> Vec<u8> {
    let mut file = b"UEF File!\0".to_vec();
    file.extend([10, 0]);
    file.extend(chunk(0x0110, &0x0F00u16.to_le_bytes())); // lead-in carrier
    file.extend(chunk(
        0x0100,
        &block("PROG", 0xFFFF1900, 0xFFFF801F, 0, &basic_program(), true),
    ));
    file.extend(chunk(0x0110, &0x0400u16.to_le_bytes()));
    file
}

fn tape_machine() -> Option<bbc_rs::machine::Bbc> {
    let mut bbc = machine()?;
    bbc.insert_tape(&uef_with_program()).unwrap();
    bbc.run_frames(150);
    Some(bbc)
}

#[test]
fn a_basic_program_loads_from_tape_and_runs() {
    let Some(mut bbc) = tape_machine() else {
        return skip("roms");
    };
    type_line(&mut bbc, "*TAPE\n");
    type_line(&mut bbc, "CHAIN \"\"\n");
    assert!(
        run_until(&mut bbc, 3000, |b| b.screen_contains("FROM TAPE")),
        "{}",
        bbc.screen_text()
    );
    assert!(bbc.screen_contains("Loading") || bbc.screen_contains("PROG"));
    assert!(bbc.bus.tape.at_end() || bbc.bus.tape.position().0 > 10);
}

#[test]
fn the_motor_runs_only_while_loading() {
    let Some(mut bbc) = tape_machine() else {
        return skip("roms");
    };
    assert!(!bbc.bus.tape.motor);
    type_line(&mut bbc, "*TAPE\n");
    type_line(&mut bbc, "LOAD \"\"\n");
    bbc.run_frames(60);
    assert!(bbc.bus.tape.motor, "the MOS switched the motor on");
    assert!(
        run_until(&mut bbc, 3000, |b| !b.bus.tape.motor),
        "and off again when done"
    );
    type_line(&mut bbc, "LIST\n");
    bbc.run_frames(60);
    assert!(
        bbc.screen_contains("10PRINT \"FROM TAPE\""),
        "{}",
        bbc.screen_text()
    );
}

#[test]
fn the_block_encoder_matches_a_known_crc() {
    // CRC-16/XMODEM of "123456789" is 0x31C3.
    assert_eq!(crc16(b"123456789"), 0x31C3);
}
