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
