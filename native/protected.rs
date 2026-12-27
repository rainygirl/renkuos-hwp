// The document library owns the password format. Only the editor's working
// copy is plain. Before returning bytes to the file writer, reopen them with
// the supplied password and compare the same content as an ordinary save.
use super::*;
pub fn convert(bytes: &[u8], pass: &[u8], xml: bool, opening: bool) -> Result<Vec<u8>> {
    if pass.is_empty() {
        return Err("문서 암호를 입력하세요.".into());
    }
    if opening {
        let doc = Core::from_bytes_with_password(bytes, pass)?;
        if doc.document().header.distribution {
            return Err("배포용 문서는 편집할 수 없습니다.".into());
        }
        serialize(&doc, 0, xml)
    } else {
        let doc = load(bytes)?;
        let data = if xml {
            doc.export_hwpx_native_with_password(pass)?
        } else {
            doc.export_hwp_with_adapter_with_password(pass)?
        };
        let check = Core::from_bytes_with_password(&data, pass)?;
        verify(&doc, &check, 0)?;
        Ok(data)
    }
}
#[test]
fn password_roundtrip() {
    for xml in [true, false] {
        let data = include_bytes!("../tests/extended.hwpx");
        let password = b"RenkuTest123!";
        let encrypted = convert(data, password, xml, false).unwrap();
        assert!(load(&encrypted).is_err());
        let decoded = convert(&encrypted, password, xml, true).unwrap();
        let c = load(&decoded).unwrap();
        assert_eq!(signature(&c, 0).unwrap()[4].3, "20");
    }
}
