# RenkuHWP의 저작권과 외부 구성 요소

Copyright © 2026 rainygirl. 새로 작성한 RenkuHWP 코드에는 [MIT 라이선스](LICENSE)가 적용됩니다. 아래 구성 요소는 각각의 저작권 표시와 사용 조건을 따릅니다.

## 문서 엔진과 입력기

- [rHWP 0.9.3](https://crates.io/crates/rhwp/0.9.3) © 2025–2026 Edward Kim, [MIT](native/rhwp.LICENSE). 빌드 중 별도 사본에 글자 폭, 조판, PDF 출력 및 변경 추적 관련 패치를 적용합니다. [ViewText 처리 코드](native/revisions/view.rs)도 원본에서 수정했습니다. [원 프로젝트의 외부 구성 요소 고지](licenses/rhwp-THIRD_PARTY_LICENSES.md)를 함께 제공합니다.
- [renkuos-koreanime](https://github.com/rainygirl/renkuos-koreanime) © 2026 rainygirl, [MIT](native/koreanime/LICENSE). [libhangul 한자 사전](native/hanja.txt) © 2005, 2006 Choe Hwanjin, [BSD 3-Clause](native/hanja.LICENSE).
- [Haiku 시간대 어댑터](native/implementation.cc) © 2020 Andrew D. Straw, [MIT](native/timezone.LICENSE).
- [Rust 의존성 목록](licenses/cargo.tsv)은 Cargo.lock에 고정된 버전과 각 패키지의 라이선스 정보를 담고 있습니다. 다른 플랫폼 전용 의존성도 포함합니다.

## 문자 데이터

- [HNC 변환 표](native/hnc_data.rs)는 [LibreOffice의 hcode.cxx](https://github.com/LibreOffice/core/blob/libreoffice-24-2/hwpfilter/source/hcode.cxx) 일부를 Rust로 변환한 파일입니다. [MPL 2.0](native/Hnc.LICENSE)이 적용되며 원본에 포함된 [Apache 2.0](licenses/Apache-2.0.txt) 고지를 유지합니다.
- [유니코드 블록](native/CharacterBlocks.inc)은 Unicode 17.0 Blocks.txt를 바탕으로 만들었습니다. © 1991–2026 Unicode, Inc. [Unicode License v3](native/Unicode.LICENSE).
- [옛한글 대조 데이터](tests/hypua2jamocomposed.txt)는 한국텍학회(KTUG) Hanyang PUA Table Project가 퍼블릭 도메인으로 공개한 자료입니다.
- Hanword2022 파일에는 한글 2022와의 호환성 확인을 위해 기록한 문자 코드, 분류 순서와 글꼴 이름이 들어 있습니다.

## 글꼴과 선택 설치 프로그램

- 나눔명조 © 2010 NHN Corporation, [SIL OFL 1.1](fonts/OFL.txt).
- Noto Emoji © 2013 Google LLC, [SIL OFL 1.1](fonts/NotoEmoji-OFL.txt).
- RenkuHanja는 GlyphWiki Project의 Hanazono에서 필요한 글자를 추려 이름을 바꾼 글꼴입니다. [Hanazono Font License](fonts/Hanazono.LICENSE)를 따릅니다.
- 패키지에 포함한 함초롬바탕과 함초롬돋움은 한글과컴퓨터의 글꼴입니다. 저장소에는 [출처와 사용 조건](fonts/HCR.md), 내려받기 스크립트와 검증값을 제공합니다.
- Windows용 한글 2022, HFT 글꼴 및 해당 글꼴에서 추출한 윤곽선 파일은 저장소에 포함하지 않습니다. [실시간 연결 도구](live/README.md)는 별도로 설치한 한글과 [PyMuPDF](https://pymupdf.readthedocs.io/en/latest/about.html)를 사용합니다. PyMuPDF에는 AGPL 또는 상용 라이선스가 적용됩니다.
