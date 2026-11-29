//! A PDF encrypted with the standard security handler (RC4, 40-bit, revision 2)
//! and an empty user password opens without asking for a password.

use md5::{Digest, Md5};
use pm_model::doc::StyleSheet;
use pm_model::page::{find_preset, PageSetup};
use pm_model::units::Pt;
use pm_pdfin::{extract, import_pdf};

const PAD: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
    0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut s: Vec<u8> = (0..=255).collect();
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
        s.swap(i, j as usize);
    }
    let (mut i, mut j) = (0u8, 0u8);
    data.iter()
        .map(|&b| {
            i = i.wrapping_add(1);
            j = j.wrapping_add(s[i as usize]);
            s.swap(i as usize, j as usize);
            b ^ s[s[i as usize].wrapping_add(s[j as usize]) as usize]
        })
        .collect()
}

fn pad(pw: &[u8]) -> Vec<u8> {
    let mut v = pw.to_vec();
    v.extend_from_slice(&PAD[..32 - pw.len().min(32)]);
    v.truncate(32);
    v
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

fn encrypted_pdf() -> Vec<u8> {
    let id0 = [7u8; 16];
    let p: i32 = -4;
    let owner_key = &Md5::digest(pad(b"owner"))[..5];
    let o = rc4(owner_key, &pad(b""));
    let mut h = Md5::new();
    h.update(pad(b""));
    h.update(&o);
    h.update(p.to_le_bytes());
    h.update(id0);
    let key = h.finalize()[..5].to_vec();
    let u = rc4(&key, &PAD);
    let obj_key = |num: u32| {
        let mut k = key.clone();
        k.extend_from_slice(&num.to_le_bytes()[..3]);
        k.extend_from_slice(&[0, 0]);
        Md5::digest(&k)[..10].to_vec()
    };
    let content = b"BT /F1 12 Tf 72 700 Td (Secret but readable text.) Tj ET".to_vec();
    let enc = rc4(&obj_key(5), &content);
    let title = rc4(&obj_key(7), b"Locked report");

    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    let mut obj = |out: &mut Vec<u8>, body: &[u8]| {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", offsets.len()).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    obj(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
    obj(&mut out, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    obj(
        &mut out,
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 5 0 R \
          /Resources << /Font << /F1 4 0 R >> >> >>",
    );
    obj(
        &mut out,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    );
    let mut s = format!("<< /Length {} >>\nstream\n", enc.len()).into_bytes();
    s.extend_from_slice(&enc);
    s.extend_from_slice(b"\nendstream");
    obj(&mut out, &s);
    obj(
        &mut out,
        format!(
            "<< /Filter /Standard /V 1 /R 2 /Length 40 /O <{}> /U <{}> /P {p} >>",
            hex(&o),
            hex(&u)
        )
        .as_bytes(),
    );
    obj(
        &mut out,
        format!("<< /Title <{}> >>", hex(&title)).as_bytes(),
    );
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes(),
    );
    for o in &offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R /Info 7 0 R /Encrypt 6 0 R /ID [<{}> <{}>] >>\nstartxref\n{xref}\n%%EOF\n",
            offsets.len() + 1,
            hex(&id0),
            hex(&id0)
        )
        .as_bytes(),
    );
    out
}

#[test]
fn empty_user_password_opens() {
    let bytes = encrypted_pdf();
    // The plain text is not visible in the file.
    assert!(!bytes.windows(6).any(|w| w == b"Secret"));
    let pages = extract(&bytes).unwrap();
    assert_eq!(pages[0].blocks[0].text, "Secret but readable text.");
    let imp = import_pdf(
        &bytes,
        "locked.pdf",
        PageSetup::for_preset(&find_preset("A5").unwrap()),
        StyleSheet::book(Pt(10.0)),
    )
    .unwrap();
    assert_eq!(imp.doc.meta.title, "Locked report");
    assert_eq!(
        imp.doc.stories[0].blocks[0].text(),
        "Secret but readable text."
    );
}
