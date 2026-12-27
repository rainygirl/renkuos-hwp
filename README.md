<img src="icon.png" width="64" align="left" alt="">

# RenkuHWP

RenkuHWP는 RenkuOS에서 HWP·HWPX 문서의 글과 표, 그림, 수식을 인쇄 지면 위에서 직접 편집할 수 있는 네이티브 문서 편집기입니다.

## 설치

RenkuOS 터미널에서 CPU에 맞는 명령으로 [패키지 저장소](https://pkgman.rainygirl.com/#apps)를 한 번만 등록합니다.

| CPU | 저장소 등록 명령 |
| --- | --- |
| ARM64 | `pkgman add-repo https://pkgman.rainygirl.com/arm64` |
| x86_64 | `pkgman add-repo https://pkgman.rainygirl.com/x86_64` |
| x86 (32비트) | `pkgman add-repo https://pkgman.rainygirl.com/x86_gcc2` |

저장소를 등록한 뒤 다음 명령으로 설치합니다.

```sh
pkgman refresh
pkgman install renkuhwp
```

Deskbar의 Applications에서 RenkuHWP를 실행합니다.

## AI 사용 고지

RenkuHWP의 일부는 AI 코딩 도구(OpenAI Codex)의 도움을 받아 개발했습니다.
ARM64, x86_64, x86용 패키지를 QEMU의 RenkuOS에서 설치하고 실행해 테스트했습니다.

## 라이선스

RenkuHWP 자체 코드는 [MIT 라이선스](LICENSE)로 배포합니다.
rHWP, 한국어 입력기, 문자 데이터와 글꼴에는 [구성 요소별 라이선스](NOTICE.md)가 적용됩니다.
