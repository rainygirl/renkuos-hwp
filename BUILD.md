# RenkuHWP 소스 빌드

## 호스트 테스트

Rust, Cargo, Python 3가 필요합니다. 저장소 루트에서 실행합니다. Cargo는 기본적으로 저장소의 fonts 디렉터리를 사용합니다. 별도 글꼴을 지정하려면 HWP_FONTS에 경로를 설정하세요.

```sh
cargo test --locked --ignore-rust-version
python3 -B desktop/check_areas.py
```

Cargo가 rHWP 0.9.3을 컴파일할 때 native/rustc.py가 빌드 디렉터리에 사본을 만들고 패치를 적용합니다. 패치 변경 후에는 `cargo clean -p rhwp`를 실행하세요. 외부 문서나 전용 글꼴이 필요한 테스트는 기본 실행에서 제외됩니다.

## RenkuOS용 빌드

교차 빌드에는 macOS 호스트와 rust-src, Clang, 대상별 Haiku SDK가 필요합니다. 패키지를 만들기 전에 `sh fonts/fetch-hcr.sh`로 함초롬 글꼴을 준비합니다.

ARM64는 g++, rc, xres, mimeset을 갖춘 RenkuOS 빌드 VM에서 링크합니다. HAIKU_SSH에는 해당 VM에서 명령을 실행할 SSH 명령을 지정합니다.

```sh
export HAIKU_SSH="ssh renku-build"
bash build.sh
sh tools/make-hpkg.sh arm64
```

Intel 빌드는 실행 중인 Docker 컨테이너의 교차 컴파일러와 SDK를 사용합니다. tools/intel.sh의 vaio-p-builder(x86), haiku-chromium(x86_64), haiku-builder(리소스 및 패키지 도구) 이름과 SDK 경로를 빌드 환경에 맞추세요. 앱 실행에는 Chromium이 필요하지 않습니다.

```sh
bash native/intel-rust.sh
bash tools/intel.sh x86_64
bash tools/intel.sh x86
sh tools/make-hpkg.sh x86_64
sh tools/make-hpkg.sh x86
```

dist에 생성되는 로컬 패키지에는 배포 저장소의 파일 속성 처리 및 서명 단계가 포함되지 않습니다.

## R Retina 화면 검증

RenkuHWP는 실행 시 RenkuOS의 기본 글꼴 크기에서 화면 배율을 읽습니다. R Retina의 Preferences → Screen → UI scale에서 배율을 바꾼 뒤 RenkuHWP를 다시 실행하세요. 다른 배율에서도 문서의 글자 크기와 용지 치수는 그대로 유지됩니다.

| 화면 배율 | 기본 글꼴 | 툴바 SVG 한 칸 | QEMU 확인 해상도 |
| --- | --- | --- | --- |
| 100% | 12pt | 24px | 1440×900 |
| 150% | 18pt | 36px | 1920×1080 |
| 200% | 24pt | 48px | 1280×800, 1440×900, 2560×1440, 2560×1600 |

[200% 실행 화면](screenshots/retina-200.png)과 비교할 때는 글꼴명, 크기 입력란, 줄간격과 상태 표시줄을 먼저 확인합니다. 창이 좁으면 툴바의 글꼴·줄간격 설명과 하단의 긴 도움말을 생략합니다. 표 안을 클릭하면 해당 셀에 선택 테두리가 나타나야 합니다. 본문을 선택해 글자 크기를 바꾼 뒤에도 선택 영역과 커서가 글자 위치에 맞아야 합니다.

```sh
cargo test --locked --ignore-rust-version toolbar_cells
cargo test --locked --ignore-rust-version retina_preview_preserves_hit_boxes
```
