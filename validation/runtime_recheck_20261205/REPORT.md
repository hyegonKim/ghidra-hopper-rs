# 런타임 네 분기 재검증과 ELF 매핑 검증 보완

2026-12-05. 기준은 당시 GitHub main의 `8486a295f6bcea97d305ca73e9bcc548b5da4660` / v0.3.1이다. 기존 Ghidra·Windows provider 변경을 보존한 상태에서 검증했다.

**실제 ARM64 Android에서 네 분기를 다시 관찰했다. ThrowNew·NewDirectByteBuffer·등록 callback은 캡처 문맥에서 해석되고, PLT header는 x17=0과 SIGSEGV가 재현돼 INCOMPLETE를 유지한다.** 이 해석 자체는 기준 버전에 이미 구현돼 있었다. 이번 수정은 잘못된 load bias/파일 오프셋의 캡처가 정상 증거처럼 적용되는 허점을 막는다.

## 발견한 버그와 수정

기존 검증은 모듈 경로·주소 범위·실행 권한·ELF 해시 및 상대 위치의 코드 바이트를 확인했지만, `/proc/self/maps`의 **파일 오프셋**을 ELF program header와 대조하지 않았다. 그래서 module base, entry, BR PC를 함께 4바이트 옮겨 상대 주소를 유지하거나, 매핑의 파일 오프셋만 바꿔도 통과했다. 코드가 같은 상대 오프셋에 있다는 검사만으로는 관찰 절대 주소가 그 파일 바이트를 가리킨다고 증명할 수 없었다.

수정한 `runtime_mapping::file_mapping_matches`는 다음 두 파일 위치가 같아야 한다고 요구한다.

```text
ELF 위치 = PT_LOAD.file_offset + (runtime_address - load_bias - PT_LOAD.virtual_address)
실제 map 위치 = maps.file_offset + (runtime_address - maps.start)
```

원본 함수의 entry·BR PC, ART 함수, 외부 callback, resolver GOT에 이 검사를 적용했다. ELF/실제 map 양쪽의 읽기·실행 권한과 범위, 파일 inode, checked arithmetic도 확인한다. anonymous JNIEnv/heap 범위 검사는 기존 방식을 유지한다. 매핑 offset의 의미는 [Linux man-pages의 proc_pid_maps 명세](https://man7.org/linux/man-pages/man5/proc_pid_maps.5.html)와 대조했다.

회귀 테스트 두 개는 수정 전 실제로 `shifted source load bias accepted` 및 `shifted load bias accepted`로 실패했고, 수정 후 통과했다. 실제 캡처를 바꾼 56개 사례에서도 기준 실행 파일은 증거를 수락하고 수정본은 종료 코드 1로 거부한다. 이 검사는 오프라인 증거의 일관성을 높이며 발행자 인증이나 현재 기기 attestation을 제공하지는 않는다.

## 같은 원본 바이너리 확보

설치된 Hopper가 업데이트되어 과거 입력과 해시가 달랐다. 로컬 `Hopper-6.6.0-demo.dmg`에서 이전 Hopper를 읽기 전용으로 추출해 **기존 SHA-256 `dad6f886261fad0d4cdd01aee6fcf57439c60d7b5c54e62fc97f0180116690e0`과 일치**함을 확인했다. 설치된 Hopper 앱은 변경하지 않았다.

Desktop에 있던 일부 ELF와 `.git/config`는 iCloud dataless 상태여서 읽기가 멈췄다. 별도 작업 복사본 `/Users/gimhyegon/src/ghidra-hopper-rs-runtime-20261205`에서 작업하고, 로컬 `metatrader5.apk`에서 ELF를 추출했다. Hopper 및 Android ELF 6개 모두 [이전 검증](../runtime_branches/verification.json)의 입력 해시와 같다. 과거와 다른 바이너리를 섞어 진행량을 비교하지 않았다.

현재 입력은 작업 복사본의 `target/runtime-recheck/inputs/hopper-6.6.0` 및 `target/runtime-recheck/inputs/arm64-v8a/`에 보존했다. 원본 앱·APK·공급사 바이너리는 커밋하지 않는다.

## 새 실제 런타임 관찰

기존 ARM64 Android 12 / API 32 AVD를 read-only, no-snapshot-save로 실행했다. fingerprint는 `google/sdk_gphone64_arm64/emulator64_arm64:12/S2B2.211203.006/8015633:userdebug/dev-keys`다. 기본 ART 두 프로세스와 CheckJNI 두 프로세스, PID **7369/7403/7436/7468**에서 네 곳씩 관찰해 새 캡처 16개를 얻었다. 사용자의 연결된 물리 기기는 실행 대상으로 사용하지 않았다. 작업이 시작한 emulator-5584는 수집 후 종료했다.

| 원본 ELF / 진입점 / BR | 실제 해석 | 기본 ART / CheckJNI 상대 위치 |
| --- | --- | --- |
| counter / `0xd80` / `0xdc8: BR x3` | JNI.ThrowNew, 슬롯 14 | libart.so `+0x59f7c8` / `+0x56e130` |
| image_processing / `0x719c` / `0x71dc: BR x3` | JNI.NewDirectByteBuffer, 슬롯 229 | libart.so `+0x422f7c` / `+0x5895cc` |
| counter / `0xd50` / `0xd5c: BR x16` | 재실행에서 등록한 callback | 분석용 provider `+0x46b8`, entry X0 문맥에 한정 |
| counter / `0x10c0` / `0x10d0: BR x17` | **GOT+0x53b0 = 0, 호출 불가능** | 원본·계측 각각 SIGSEGV, PC=0·fault address=0 |

기존 [probe의 원본/BRK 관찰 방식](../runtime_branches/REPORT.md)을 그대로 사용했다. 원본 명령으로 한 번 실행한 뒤, 두 번째 호출의 BR을 프로세스 전용 BRK로 대체해 레지스터를 읽고 signal context로 대상에 전송했다. 원래 워드·권한·handler를 복구했다. 디스크 ELF는 변경하지 않았다.

ThrowNew는 IOException 클래스·메시지·native return을 8회 확인했다. 버퍼 함수는 128바이트 저장소의 offset=7, length=31을 사용해 반환 주소·capacity·내용을 8회 확인했다. 앞선 BLR x8의 GetDirectBufferAddress 슬롯 230도 해석했다. callback은 원본 atexit 등록 경로와 `__cxa_finalize`를 통해 8회 실행하고 null guard도 4회 확인했다. resolver fault는 8회 관찰했다. BR 직전 관찰은 총 16회다.

이 callback은 probe가 제공한 실제 입력이며 원래 MetaTrader 앱의 모든 callback을 대표하지 않는다. PLT 결과는 이번 Bionic에서 해당 header를 직접 호출한 문맥에 한정된다. 원래 앱 전체의 실행 검증이나 외부 ART/callback 본문의 디컴파일은 이번 범위가 아니다. 캡처와 해시·매핑·코드는 각 JSON에 보존했다.

`capture.py --output-root`를 추가해 새 캡처와 runtime 이미지를 별도 디렉터리에 수집했다. 과거 프로필과 provider 이미지를 덮어쓰지 않았다.

## 동일 조건 비교 결과

기준·수정본에 같은 입력 7개, 진입점 172개, 명령 작업 예산 128/512/2,048을 주어 **516쌍**을 비교했다. 모든 명령 수·작업량·상태·미지원/간접 분기·ObjC 호출 수가 같다. 기준 결과도 지난 라운드 516개 행과 모두 일치했다. 입력 해시는 실행 전후 같았다.

| 예산 | 지원 범위 내 종료, 기준→수정 | 출력 명령 합, 기준→수정 |
| --- | ---: | ---: |
| 128 | 146→146 | 5,067→5,067 |
| 512 | 163→163 | 7,707→7,707 |
| 2,048 | 168→168 | 8,737→8,737 |

새 캡처 16개 각각을 같은 옵션·경로·예산으로 양쪽 실행 파일에 제공한 **48쌍**도 통과했다. 각 행은 네 프로세스 × 세 예산의 12쌍이다.

| 문맥 | 기준 명령/작업/종료 | 수정 명령/작업/종료 |
| --- | --- | --- |
| ThrowNew | 23/23/0 | 23/23/0 |
| NewDirectByteBuffer | 17/17/0 | 17/17/0 |
| 등록 callback | 5/5/0 | 5/5/0 |
| null resolver | 5/5/**2** | 5/5/**2**, runtime fault 명시 |

명령 주소 집합도 원래 정적 분석과 같다. 추가 명령 진행량을 만든 변경이 아니라 유효한 해석을 유지하면서 잘못된 증거를 거부한 변경이다. 캡처 없이 네 런타임 대상을 자동으로 지정하지 않는다.

**주소·매핑 변조 56건**은 기준이 모두 수락했지만 수정본이 모두 거부했다. source base/entry/PC 동시 이동, source map file offset 변경, provider base/target 동시 이동, provider map file offset 변경을 포함한다. null resolver에는 source 두 종류만 적용한다. 같은 JSON을 stdin과 읽기 전용 provider fd로 양쪽 CLI에 전달했으며, 유효한 stdin 문맥 16쌍도 먼저 확인해 전달 방식으로 인한 실패를 배제했다. 변조 종류는 [mutations.json](mutations.json), 전체 결과는 [verification.json](verification.json)에 있다.

부분 예산 검사 24건, 과거 JNI 캡처 회귀 12쌍도 통과했다. 디버그 전체 **169개**, 관련 릴리스 **22개** 테스트, Rust 1.100.1 Clippy `--all-targets -- -D warnings`, rustfmt 및 `git diff --check`를 통과했다. 최신 Rust lint에 맞춘 동등한 배열/배수/레지스터 초기화 표현을 정리했다. 병렬 실행 시 shell 시작 전에 만료되던 process-group 테스트의 대기 시간을 300ms→2초로 조정했으며 자식 PID 관찰·정리·부모 생존 검사는 유지했다. 이 변경은 테스트의 시간 예산이며 분석 명령 예산은 그대로다.

Hopper selector 51개·검증된 ObjC stub 50개를 유지했다. 출력 명령 합에는 진입점 사이의 중복 CFG가 포함되며 전체 프로그램의 실행 커버리지 비율을 뜻하지 않는다.

## 식별 및 재현

- 기준 release SHA-256: `5eba9227700517b788f2abcd7e71336ae4da488699ea844cfc06747dcf832dbf`.
- 수정 release·설치본 SHA-256: `4637a547f248818bda7a7f152295939bb3f67ef7d31d3922726d3d80a1cb81f1`.
- ART SHA-256: `2ed780ea89adc6540d0a1ea1a68d563c5da0837eeb9f50e474919dc7f783f721`.
- callback provider SHA-256: `689176c0a7489ec2a84499afd9888661ebd12908e374ae1f9739eadf35d3221c`.

기준 실행 파일은 `target/runtime-recheck/before-8486a29`, 기존 설치본은 `target/runtime-recheck/installed-before-31f8db7`에 보존했다.

ARM64 Mac, Rust 1.100.1, Python 3, Android SDK/NDK 27.1.12297006, JDK 11을 사용했다. 새 수집 예:

```sh
python3 validation/runtime_branches/capture.py \
  --sdk /path/to/Android/sdk --ndk /path/to/ndk/27.1.12297006 \
  --java-home /path/to/JDK11 --elf-dir /path/to/original/arm64-v8a \
  --device emulator-5584 --output-root /path/to/new-capture-directory
```

stdout의 각 프로필을 새 디렉터리에 이름별 JSON으로 저장한다. 이번에 보존한 관찰과 runtime 이미지를 덮어쓰지 않는다. 이번 프로필과 일치하는 ART/provider 이미지가 `build/`에 있어야 한다.

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo build --release
cargo test --release --test runtime_branch --test jni_runtime --test honesty
python3 validation/runtime_recheck_20261205/verify.py \
  --baseline target/runtime-recheck/before-8486a29 \
  --candidate target/release/ghidra-hopper-rs \
  --hopper target/runtime-recheck/inputs/hopper-6.6.0 \
  --elf-dir target/runtime-recheck/inputs/arm64-v8a
```

verify.py의 JSON stdout을 보존한 결과가 verification.json이다. 상용 입력·pulled ART·생성 provider는 커밋하지 않는다.
