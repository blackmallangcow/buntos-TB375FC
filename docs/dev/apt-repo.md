# buntOS apt 저장소 내기 (TB375FC 포크)

자체 컴포넌트(`buntos-desktop`, `buntos-agent`, `buntos-face`, `buntos-foot`), 보드 꾸러미(`buntos-tb375fc-board`), 커널 꾸러미(`buntos-tb375fc-kernel-<n>`)를 기기가 `apt`로 받도록 내는 법이다. 설계는 ARCHITECTURE 10장의 패키지 형식과 설치기·복구 설계안 7.1a절에 있고, 도구는 `tools/repo/`에 있다.

## 한눈에 보기

저장소는 이 포크의 GitHub Release 위에 둔 apt 평평한 저장소(flat repository)다. 따로 서버나 Pages를 두지 않는다.

- 색인: 태그 `apt`인 Release 하나(사전 공개)에 `InRelease`, `Release`, `Release.gpg`, `Packages`, `Packages.xz`, 공개 키 `buntos-archive-keyring.pgp`를 둔다.
- 꾸러미: 발행마다 태그 `pkg-<UTC 날짜>-<시각>`인 Release 하나에 그때 새로 낸 `.deb`를 둔다. 태그는 그 꾸러미를 만든 커밋에 단다(GPL 대응 소스). 한 번 올린 꾸러미 Release는 바꾸지 않는다.
- `Packages`의 `Filename`이 `<태그>/<파일>`이라 색인 하나가 여러 Release의 꾸러미를 가리킨다. 갈래(커널은 빌드 번호를 뗀 이름)와 아키텍처마다 가장 새 세 판만 색인에 남기고, 꾸러미가 다 빠진 꾸러미 Release는 올릴 때 지운다.

쓰는 사람은 시스템 설정 › 소프트웨어 업데이트에서 받는다([설계안](../design/ARCHITECTURE.md) 5.5.2절). 새로 내면 켜져 있는 기기가 하루 안에 알린다.

기기의 원천은 아래와 같다. 틀은 `tools/repo/client/buntos.sources.in`이고, 고정 설정 `tools/repo/client/buntos.pref`가 이 저장소에서는 `buntos-*`만 받게 한다(그 밖은 -1이라 Debian 꾸러미를 덮지 못한다).

```
Types: deb
URIs: https://github.com/blackmallangcow/buntos-TB375FC/releases/download/
Suites: apt/
Signed-By: /usr/share/keyrings/buntos-archive-keyring.pgp
```

이 저장소의 서명 키는 2026-12-11에 사용자의 맥에서 만들었다. 주 키는 `1B5A CCB2 9B0B C11D 40E4 F14F DBAD 6F56 C50B 9EC7`(Ed25519, 인증만, 만료 없음)이고 서명 부키는 `ABBA 95B6 F6CC 9B15 2055 785F 2DD9 5020 5F5B F215`(Ed25519, 2031-12-10까지)다. 공개 키 `bsp/lenovo-tb375fc/mkosi.extra/usr/share/keyrings/buntos-archive-keyring.pgp`, 원천 `…/etc/apt/sources.list.d/buntos.sources`, 고정 `…/etc/apt/preferences.d/buntos.pref`가 이미지와 보드 꾸러미에 들어간다. `tools/repo/test.sh`가 공개 키의 지문과, 원천·고정 설정이 `tools/repo/client/`의 틀과 같은지 본다. 키를 바꾸면 이 문단과 시험의 지문을 함께 고친다.

발행은 세 단계이고 하는 자리가 다르다. 키가 있는 맥에서 도는 코드를 줄이려고 나눴다.

| 단계 | 어디서 | 도구 | 필요한 것 |
|---|---|---|---|
| 만들기 | 빌드 VM | `tools/repo/build.py` | 꾸러미 `.deb`, 저장소에 넣은 공개 키(지난 색인 확인용). 비밀 키는 쓰지 않는다 |
| 서명 | 맥 | `tools/repo/sign.sh` | 서명 부키(GnuPG) |
| 올리기 | 맥 | `tools/repo/publish.sh` | 이 포크에 쓰기 권한이 있는 `gh` 로그인, `gpgv`, `curl` |

빌드 VM은 저장소 폴더를 맥과 같은 경로로 함께 쓴다(`docs/dev/environment.md` 1절). 그래서 묶음을 저장소 안의 `.handoff/`(git이 보지 않는다)에 만들면 맥에서 그대로 서명하고 올린다.

## 1. 서명 키 만들기 (맥, 처음 한 번)

비밀 키는 맥에서만 만들고 저장소, CI, 빌드 VM, 태블릿 어디에도 두지 않는다. 주 키는 인증만 하고 오프라인 사본으로 두며, 서명은 부키로 한다. Debian forky의 apt는 SHA-1 결합 서명을 거부하고 RSA-2048은 2030-02-01까지만 받으므로 Ed25519로 만든다.

```bash
brew install gnupg   # 없으면
gpg --quick-generate-key "buntOS-TB375FC archive signing key" ed25519 cert never
```

암호를 묻는다. 출력의 `pub` 아래 40자가 주 키 지문이다.

```bash
FPR=<주 키 지문 40자>
gpg --quick-add-key "$FPR" ed25519 sign 5y
gpg --list-keys --with-subkey-fingerprints "$FPR"
```

`sub … [S] [expires: …]`가 5년짜리 서명 부키다.

주 키를 오프라인으로 옮긴다. USB 메모리처럼 떼어 둘 곳에 비밀 키 전체와 해지 인증서를 둔다. 해지 인증서는 키를 만들 때 GnuPG가 `~/.gnupg/openpgp-revocs.d/`에 만들어 둔다.

```bash
gpg --armor --export-secret-keys "$FPR" > /Volumes/<USB>/buntos-archive-secret.asc
cp ~/.gnupg/openpgp-revocs.d/"$FPR".rev /Volumes/<USB>/
```

그다음 맥에서 주 키의 비밀 부분만 지운다. 아래 목록에서 `sec` 줄 밑의 첫 `Keygrip`이 주 키다.

```bash
gpg --with-keygrip --list-secret-keys "$FPR"
rm ~/.gnupg/private-keys-v1.d/<주 키 Keygrip>.key
gpg --list-secret-keys "$FPR"   # sec#이면 주 키가 맥에 없다. ssb는 남아 있어야 한다
```

공개 키는 기기가 믿는 사본으로 저장소에 넣는다. 지문이 `$FPR`인지 보고 커밋한다.

```bash
mkdir -p bsp/lenovo-tb375fc/mkosi.extra/usr/share/keyrings
gpg --export --export-options export-minimal "$FPR" \
  > bsp/lenovo-tb375fc/mkosi.extra/usr/share/keyrings/buntos-archive-keyring.pgp
gpg --show-keys bsp/lenovo-tb375fc/mkosi.extra/usr/share/keyrings/buntos-archive-keyring.pgp
```

원천과 고정 설정(`tools/repo/client/`)은 이 키와 같은 커밋에 보드의 `mkosi.extra`로 넣는다. 원천이 키보다 먼저 기기에 들어가면 `apt update`가 실패한다.

## 2. 발행하기

### 만들기 (빌드 VM)

```bash
cd <저장소>   # 맥과 같은 경로
out=.handoff/apt/$(date -u +%Y%m%d-%H%M%S)
mkdir -p .handoff/apt
tools/repo/build.py --out "$out" --previous github <꾸러미 .deb…>
```

- 꾸러미는 `tools/package/build.sh`의 출력(이미지 빌드에서는 `$BUNTOS_BUILD_DIR/<보드>/debs/`)과 커널 꾸러미(`kernel/tb375fc/package.sh`의 출력)다. Rust 프로그램이 든 자체 컴포넌트 꾸러미(`buntos-desktop`·`buntos-agent`·`buntos-face`)에는 담은 외부 크레이트의 라이선스 고지(`/usr/share/doc/<꾸러미>/THIRD-PARTY-LICENSES`)가 있어야 하고, 없으면 `build.py`가 받지 않는다. 고지는 2026-12-11에 넣었으니 그 전 커밋으로 만든 꾸러미는 다시 만든다.
- `--previous github`은 지금 올라 있는 색인(`apt` Release의 `InRelease`, `Packages`)을 받아 저장소의 공개 키로 확인하고 이어 낸다. 처음 발행만 `--previous -`다.
- 자체 컴포넌트와 보드 꾸러미는 같은 판(`= 판`)으로 서로 기대므로 함께 준다. 하나라도 빠지면 멈춘다. 다만 보드 꾸러미가 빠진 것은 지난 색인에 그것이 있을 때만 안다. 1.0.6의 첫 발행에서는 직접 챙긴다. 이 꾸러미들의 내용(판 글자와 파일 시각을 뺀 것)이 지난 판과 모두 같으면 내지 않고 3으로 끝난다.
- `+dirty`·`+shallow` 판, `~`가 든 판(GitHub Release가 자산 이름의 `~`를 `.`로 바꿔 apt가 받지 못한다. `+`는 그대로다), 이미 낸 판보다 낮은 판, 이미 낸 판과 이름·판이 같은데 바이트가 다른 꾸러미는 받지 않는다.

### 서명 (맥)

```bash
tools/repo/sign.sh --out "$out" --key "$FPR"
```

서명하기 전에 이번에 새로 넣는 꾸러미를 보인다. 뜻밖의 것이 있으면 암호 창에서 그만둔다. 기기가 믿는 키로 서명했는지 여기서 보려면 `--keyring bsp/lenovo-tb375fc/mkosi.extra/usr/share/keyrings/buntos-archive-keyring.pgp`를 준다(올리기는 이 확인을 늘 한다).

### 올리기 (맥)

```bash
gh auth status
tools/repo/publish.sh --out "$out"
```

다시 확인(서명, 해시, 목록 밖 파일, 그 사이 다른 발행)한 뒤 무엇을 올리고 지울지 보이고 묻는다. 차례는 꾸러미 Release(초안으로 올려 GitHub가 붙인 자산 이름·크기를 맞댄 뒤 공개), 기기가 받는 주소에서 새 `.deb`를 apt와 같은 경로로 받아 보기(apt는 `+`를 `%2b`로 바꿔 요청한다), 색인 파일(`InRelease`는 맨 끝), 빠진 옛 꾸러미 Release 지우기다. 믿는 키는 저장소의 공개 키다. 아직 넣지 않았으면 지문을 확인하고 `--keyring "$out/index/buntos-archive-keyring.pgp"`를 준다.

### 60일마다

`Release`의 `Valid-Until`은 60일이다. 낡은 색인을 되풀이해 보내 업데이트를 막는 공격을 그 기간으로 줄인다. 그 안에 새로 내지 않으면 기기의 `apt update`가 "expired"로 실패하므로, 꾸러미는 그대로 두고 날짜만 새로 서명해 올린다.

```bash
tools/repo/build.py --out "$out" --previous github --refresh   # 빌드 VM
tools/repo/sign.sh --out "$out" --key "$FPR"                     # 맥
tools/repo/publish.sh --out "$out"                               # 맥
```

기한은 `sign.sh`가 서명한 뒤 보인다. 기간은 `build.py --valid-days`로 바꾼다.

## 3. 멈췄을 때

- **"그 사이 다른 발행이 있었다"**: 묶음을 만든 뒤 다른 발행이 올라갔다. `build.py --previous github`부터 다시 한다.
- **중간에 멈춤**(네트워크 따위): 같은 명령으로 다시 돌리면 이어 간다. 이미 올라간 꾸러미 Release는 자산이 같을 때만 그대로 쓴다. `InRelease`를 바꿔 올리던 중이라 색인에 `InRelease`가 없으면 확인할 것이 없어 `--resume`을 붙여야 이어 간다.
- **"기기 주소에서 …를 받지 못했다"**: 꾸러미 Release는 공개했지만 색인은 바꾸지 않았으니 기기는 지난 색인을 본다. 공개 직후 늦은 것이면 몇 분 뒤 같은 명령으로 이어 간다. 계속 안 되면 메시지의 주소를 브라우저나 `curl -IL`로 열어 보고, 그만두려면 메시지대로 그 꾸러미 Release를 지운다.
- **"immutable releases가 켜져 있어…"**: 저장소 설정의 immutable releases가 켜진 뒤 공개한 Release는 자산을 바꾸거나 지울 수 없고, Release를 지워도 그 태그 이름을 다시 쓸 수 없다. 색인 Release(`apt`)가 그렇게 잠기면 모든 기기의 원천을 바꿔야 하므로, 색인 Release를 처음 만들 때는 이 설정이 꺼져 있어야 한다. 이미 만든 색인 Release는 뒤에 켜도 그대로 바꿀 수 있고, 꾸러미 Release는 초안에 자산을 다 올린 뒤 공개하므로 켜져 있어도 된다.
- **기기에서 "Hash Sum mismatch"**: 색인을 바꿔 올리는 몇 초 사이에 갱신했다. Release 자산에는 폴더가 없어 apt의 by-hash를 쓸 수 없다. 다시 `apt update`하면 풀린다.

## 4. 키 관리

- 서명 부키는 5년 뒤 끝난다. 그 전에 오프라인 주 키를 들여와 `gpg --quick-set-expire "$FPR" 5y <부키 지문>`으로 늘리고, 공개 키를 다시 내 기기에 보낸다. 공개 키는 보드 꾸러미에 있으므로, 옛 부키가 끝나기 전에 새 공개 키를 담은 보드 꾸러미를 옛 부키로 서명해 먼저 낸다.
- 부키를 잃거나 새어 나갔으면 오프라인 주 키로 그 부키를 해지하고 새 부키를 만든 뒤 위처럼 공개 키를 다시 보낸다. 주 키가 새어 나갔으면 해지 인증서로 해지하고 새 키로 처음부터 한다.

## 5. 시험

`tools/repo/test.sh`는 root가 아니어도 돈다. 대역 꾸러미, 임시 키, GitHub Release를 로컬 폴더로 흉내 내는 가짜 `gh`로 진짜 `apt-ftparchive`·`gpg`·`apt-get`을 돌리고 네트워크는 쓰지 않는다. 필요한 것은 python3, dpkg-deb, apt-utils, apt, gpg, gpgv, git, curl, dash, xz이고 shellcheck가 있으면 함께 돈다.

## 6. 쓰는 것과 라이선스

- `apt-ftparchive`(apt-utils, GPL-2.0-or-later), GnuPG(GPL-3.0-or-later), GitHub CLI `gh`(MIT)는 명령으로 부르기만 하고 링크하지 않는다. 만든 색인과 서명은 이 도구들의 파생물이 아니다. `build.py`는 파이썬 표준 라이브러리만 쓴다.
- GitHub Release는 파일 하나가 2 GiB 미만이어야 하고 Release 하나에 자산 1000개까지 둔다. Release 전체 크기와 전송량에는 한도가 없다(GitHub 문서 "About releases").
