// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// 화면의 글. 글꼴(fonts/)에는 여기와 index.html에 나오는 글자만 들어 있다. 글을 고치면
// recovery/fonts/mkfont.py를 다시 돌린다.
// [이름]은 태블릿의 키다.

export const TITLE = 'buntOS 설치';
export const STEPS = ['태블릿 연결', '파일 선택', '설치 프로그램 굽기', '태블릿에서 확인', 'buntOS 설치'];

export const ERASES = '안드로이드의 앱, 파일, 계정이 지워집니다. 안드로이드 시스템은 남으므로 나중에 돌아갈 수 있습니다.';
export const CONNECT =
  '태블릿을 끄고 [음량 +] 와 [전원] 을 함께 누르십시오. 메뉴가 나오면 [음량 -] 로 fastboot를 고른 뒤 USB로 연결하십시오.';
export const NEEDS_UNLOCK = '판 내리기와 언락을 먼저 마쳐야 합니다.';
export const GUIDE = '방법 보기';
export const CONNECT_BUTTON = '태블릿 연결';
export const AGAIN_BUTTON = '다시 연결';

/** 설치할 수 없는 상태: 제목, 설명 */
export const BLOCKED = {
  locked: ['이 태블릿은 잠겨 있습니다', () => '언락한 뒤 다시 연결하면 여기서 이어집니다. 언락하면 태블릿의 내용이 모두 지워집니다.'],
  fastbootd: ['부트로더가 아니라 안드로이드의 fastboot입니다', () => '태블릿을 끄고 [음량 +] 와 [전원] 을 함께 눌러 다시 켜십시오.'],
  unknown: ['지원하지 않는 기기입니다', v => `이 페이지는 ${v.known}에만 설치합니다. 연결한 기기: ${v.product ?? '알 수 없음'}`],
  untried: ['아직 설치할 수 없는 모델입니다', v => `이 모델(${v.model})은 하드웨어가 같지만 안드로이드가 있는 자리가 달라 준비하고 있습니다.`],
  slot: ['안드로이드가 옮겨져 있지 않습니다', v => `지금 설치하면 안드로이드를 덮어씁니다. 판 내리기를 마쳐 안드로이드가 슬롯 ${v.slot}에서 켜지는지 본 뒤 다시 연결하십시오.`],
  layout: ['저장 공간이 예상과 다르게 나뉘어 있습니다', v => `아무것도 바꾸지 않고 멈췄습니다. ${v.part}: ${v.size === null ? '읽지 못함' : v.size}`],
  already: ['buntOS 자리가 이미 있습니다', () => '설치하다 멈춘 태블릿이면 다시 켠 뒤 이어서 설치합니다. 쓰던 buntOS가 있으면 지우지 않고 그대로 켭니다.'],
  board: ['이 이미지와 맞지 않는 기기입니다', () => '다른 기기의 설치 화면이 연결됐습니다.'],
};
export const UNLOCK_GUIDE = '언락 방법 보기';
export const RESUME_BUTTON = 'buntOS로 다시 켜기';

export const ERRORS = {
  busy: ['태블릿을 열지 못했습니다', 'fastboot나 adb를 쓰는 다른 프로그램과 이 페이지를 연 다른 탭을 닫고 다시 연결하십시오.'],
  busyLinux: ['태블릿을 열지 못했습니다', 'fastboot나 adb를 쓰는 다른 프로그램이 없으면 USB 권한 때문입니다. 터미널에서 아래 명령을 실행하고 케이블을 다시 꽂은 뒤 연결하십시오.'],
  silent: ['태블릿이 답하지 않습니다', '태블릿을 끄고 다시 켠 뒤 연결하십시오.'],
  refused: ['태블릿이 거절했습니다', '다시 연결해도 같으면 아래 내용을 알려 주십시오.'],
  other: ['계속하지 못했습니다', '다시 연결해도 같으면 아래 내용을 알려 주십시오.'],
};

/** 배포판의 android-udev-rules는 제조사 번호로 골라서 태블릿의 설치 모드(1d6b:0104)를 모른다. 인터페이스로 고른다 */
export const UDEV =
  `echo 'SUBSYSTEM=="usb", ENV{ID_USB_INTERFACES}=="*:ff4203:*", TAG+="uaccess"' | sudo tee /etc/udev/rules.d/70-buntos-install.rules`;
export const COPY_COMMAND = '명령 복사';

export const imageTitle = version => `buntOS ${version} 이미지`;
export const imageHelp = size => `내려받은 뒤 그 파일을 선택하십시오. ${size}`;
export const DOWNLOAD = '내려받기';
export const CHOOSE = '파일 선택';
export const STOCK_TITLE = '레노버 펌웨어 묶음';
export const stockHelp = release => `판을 내릴 때 쓴 ${release} 폴더. vendor_boot와 dtbo만 읽습니다.`;
export const CHOOSE_FOLDER = '폴더 선택';
export const CHECKED = '확인함';
export const checking = percent => (percent === null ? '확인하는 중' : `확인하는 중 ${percent}%`);
export const IMAGE_BAD = {
  size: version => `buntOS ${version} 이미지가 아니거나 다 받지 못한 파일입니다.`,
  hash: () => '파일이 손상됐습니다. 다시 내려받으십시오.',
  read: () => '파일을 읽지 못했습니다. 다시 선택하십시오.',
};
export const STOCK_BAD = {
  missing: v => `이 폴더에 ${v.name}가 없습니다.`,
  other: (v, release) => `${v.name}가 ${release} 판의 것이 아닙니다.`,
  mixed: () => 'vendor_boot와 dtbo의 판이 서로 다릅니다.',
  read: () => '폴더를 읽지 못했습니다. 다시 선택하십시오.',
};
export const START = '설치 시작';
export const CONNECTING = '연결하는 중';
export const RESUMING = '이 태블릿은 설치하던 중입니다. 이미지를 선택하면 받은 곳부터 이어집니다.';

export const FLASHING = '태블릿으로 보내는 중';
export const FLASH_SLOW = '태블릿이 받는 속도가 느려 7분쯤 걸립니다.';
export const FLASH_REPLUG = '연결이 끊겼습니다. 태블릿을 fastboot로 켜 다시 연결하면 남은 것부터 굽습니다.';

export const RECONNECT = '태블릿이 다시 켜져 “buntOS 설치” 화면이 나오면 한 번 더 연결하십시오.';
export const WAITING = '태블릿이 저장 공간을 살펴보고 있습니다.';
export const CONFIRM = '태블릿 화면에서 지울 내용을 확인하고 태블릿의 [전원] 키를 3초 동안 누르십시오.';
export const CANCEL = '취소';
export const CANCELLED = '설치를 취소했습니다. 태블릿은 바뀌지 않았습니다.';
export const LEFT = '확인을 기다리다 연결이 끊겼습니다. 태블릿은 바뀌지 않았습니다.';

export const PREPARING = '저장 공간을 나누는 중';
export const sending = (done, all) => `보내는 중 · ${done} / ${all}`;
export const SEND_NOTE = '케이블이 빠지면 다시 연결하십시오. 받은 곳부터 이어집니다.';
export const SEND_REPLUG = '연결이 끊겼습니다. 다시 연결하면 받은 곳부터 이어집니다.';
export const FAILED = ['설치하지 못했습니다', '태블릿 화면의 안내에 따라 다시 시도하면 여기서도 이어집니다.'];

export const DONE_TITLE = '케이블을 빼도 됩니다';
export const DONE = '태블릿이 혼자 마저 설치하고 다시 켜집니다. 언어를 고르는 화면이 나오면 끝입니다.';
export const TABLE_TITLE = '원래 파티션 표를 내려받았습니다';
export const tableHelp = name => `${name}. buntOS를 지우고 안드로이드에 저장 공간을 모두 돌려줄 때 필요합니다.`;
export const TABLE_AGAIN = '다시 내려받기';

export const BROWSER_TITLE = 'Chrome이나 Edge에서 여십시오';
export const BROWSER = '이 브라우저는 웹 페이지가 USB 기기에 연결하는 기능을 지원하지 않습니다.';
export const COPY = '주소 복사';
export const COPIED = '복사함';
export const LOAD_FAILED = ['설치 정보를 읽지 못했습니다', '페이지를 새로 고치십시오.'];

export const unlocked = storage => (storage === 'unlocked' ? '언락됨' : `언락됨 · ${storage}`);
export const filesChecked = n => `${n}개 확인함`;
export const percentDone = n => `${n}% 됨`;
export const timeLeft = seconds =>
  seconds === null ? '' : seconds < 60 ? '1분 안에 끝남' : `약 ${Math.ceil(seconds / 60)}분 남음`;
export const bytes = n => (n >= 1e9 ? `${(n / 1e9).toFixed(2)} GB` : `${Math.round(n / 1e6)} MB`);
