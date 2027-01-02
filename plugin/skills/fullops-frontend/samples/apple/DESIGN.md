---
version: alpha
name: Apple 스타일 (UI+UX)
description: Apple Human Interface Guidelines를 바탕으로 우리 말로 다시 쓴 디자인 표준. 화면 모양과 사용 경험 규칙을 한 파일에 담았다. 공식 파일이 아니다.
colors:
  primary: "#0066CC"
  on-primary: "#FFFFFF"
  primary-pressed: "#0052A3"
  link: "#0066CC"
  background: "#FFFFFF"
  background-grouped: "#F2F2F7"
  surface: "#FFFFFF"
  fill: "#E5E5EA"
  on-fill: "#000000"
  label: "#000000"
  label-secondary: "#636366"
  separator: "#C7C7CC"
  control-border: "#85858B"
  error: "#C5001F"
  on-error: "#FFFFFF"
  success: "#00752B"
  warning: "#A84600"
  dark:
    primary: "#5CB8FF"
    on-primary: "#000000"
    primary-pressed: "#8CCDFF"
    link: "#5CB8FF"
    background: "#000000"
    background-grouped: "#000000"
    surface: "#1C1C1E"
    fill: "#2C2C2E"
    on-fill: "#FFFFFF"
    label: "#FFFFFF"
    label-secondary: "#AEAEB2"
    separator: "#48484A"
    control-border: "#8E8E93"
    error: "#FF6165"
    on-error: "#000000"
    success: "#4AD968"
    warning: "#FFA056"
typography:
  large-title: { fontFamily: "-apple-system, system-ui, Apple SD Gothic Neo, Pretendard, sans-serif", fontSize: 34px, fontWeight: 700, lineHeight: 41px }
  title-1: { fontFamily: "-apple-system, system-ui, Apple SD Gothic Neo, Pretendard, sans-serif", fontSize: 28px, fontWeight: 700, lineHeight: 34px }
  title-2: { fontFamily: "-apple-system, system-ui, Apple SD Gothic Neo, Pretendard, sans-serif", fontSize: 22px, fontWeight: 700, lineHeight: 28px }
  title-3: { fontFamily: "-apple-system, system-ui, Apple SD Gothic Neo, Pretendard, sans-serif", fontSize: 20px, fontWeight: 600, lineHeight: 25px }
  headline: { fontFamily: "-apple-system, system-ui, Apple SD Gothic Neo, Pretendard, sans-serif", fontSize: 17px, fontWeight: 600, lineHeight: 22px }
  body: { fontFamily: "-apple-system, system-ui, Apple SD Gothic Neo, Pretendard, sans-serif", fontSize: 17px, fontWeight: 400, lineHeight: 22px }
  subhead: { fontFamily: "-apple-system, system-ui, Apple SD Gothic Neo, Pretendard, sans-serif", fontSize: 15px, fontWeight: 400, lineHeight: 20px }
  button: { fontFamily: "-apple-system, system-ui, Apple SD Gothic Neo, Pretendard, sans-serif", fontSize: 17px, fontWeight: 600, lineHeight: 22px }
  footnote: { fontFamily: "-apple-system, system-ui, Apple SD Gothic Neo, Pretendard, sans-serif", fontSize: 13px, fontWeight: 400, lineHeight: 18px }
  caption: { fontFamily: "-apple-system, system-ui, Apple SD Gothic Neo, Pretendard, sans-serif", fontSize: 12px, fontWeight: 400, lineHeight: 16px }
spacing: { xs: 4px, sm: 8px, md: 12px, lg: 16px, xl: 24px, xxl: 32px, section: 48px, control: 44px, field: 44px, target-min: 44px, button-x: 20px }
rounded: { sm: 8px, md: 12px, lg: 18px, full: 9999px }
motion:
  state-change: { duration: 150ms, delay: 0ms, timingFunction: "ease-out" }
  surface-enter: { duration: 300ms, delay: 0ms, timingFunction: "cubic-bezier(0.2, 0, 0, 1)" }
  surface-exit: { duration: 200ms, delay: 0ms, timingFunction: "ease-in" }
components:
  button-primary: { backgroundColor: "{colors.primary}", textColor: "{colors.on-primary}", typography: "{typography.button}", rounded: "{rounded.full}", padding: "{spacing.sm} {spacing.button-x}", height: "{spacing.control}" }
  button-primary-pressed: { backgroundColor: "{colors.primary-pressed}", textColor: "{colors.on-primary}" }
  button-secondary: { backgroundColor: "{colors.fill}", textColor: "{colors.on-fill}", typography: "{typography.button}", rounded: "{rounded.full}", padding: "{spacing.sm} {spacing.button-x}", height: "{spacing.control}" }
  button-destructive: { backgroundColor: "{colors.surface}", textColor: "{colors.error}", typography: "{typography.button}", rounded: "{rounded.full}", padding: "{spacing.sm} {spacing.button-x}", height: "{spacing.control}" }
  text-link: { backgroundColor: "{colors.background}", textColor: "{colors.link}", typography: "{typography.body}" }
  text-field: { backgroundColor: "{colors.surface}", textColor: "{colors.label}", typography: "{typography.body}", rounded: "{rounded.md}", padding: "{spacing.sm} {spacing.md}", height: "{spacing.field}" }
  field-hint: { backgroundColor: "{colors.surface}", textColor: "{colors.label-secondary}", typography: "{typography.footnote}" }
  field-error: { backgroundColor: "{colors.surface}", textColor: "{colors.error}", typography: "{typography.footnote}" }
  list-row: { backgroundColor: "{colors.surface}", textColor: "{colors.label}", typography: "{typography.body}", padding: "{spacing.sm} {spacing.lg}", height: "{spacing.target-min}" }
  card: { backgroundColor: "{colors.surface}", textColor: "{colors.label}", rounded: "{rounded.lg}", padding: "{spacing.lg}" }
  status-success: { backgroundColor: "{colors.surface}", textColor: "{colors.success}", typography: "{typography.subhead}" }
  status-warning: { backgroundColor: "{colors.surface}", textColor: "{colors.warning}", typography: "{typography.subhead}" }
  dialog: { backgroundColor: "{colors.surface}", textColor: "{colors.label}", rounded: "{rounded.lg}", padding: "{spacing.xl}", width: 320px }
---

# Apple 스타일 디자인 표준

## Overview

내용이 주인공이고 조작 요소는 한발 물러난다. 처음 보는 사람도 익숙한 방식으로 쓸 수 있고, 실수해도 되돌릴 수 있는 화면을 만든다. Apple이 내세우는 여덟 원칙(목적, 주도권, 책임, 익숙함, 유연함, 단순함, 완성도, 즐거움)이 서로 부딪히면 사용자의 주도권과 안전을 먼저 본다. [HIG design-principles] [제안]

**이 파일을 읽는 법**

- 위쪽 값(토큰)이 기준이고, 아래 글은 그 값을 쓰는 이유와 방법이다. 코드에는 색 코드 대신 토큰 이름을 쓴다.
- 규칙 번호는 만들 때와 검사할 때 같은 이름으로 쓴다. `NAV-1`처럼 숫자만 있으면 네 회사 샘플이 같은 문장을 쓰는 공통 규칙이고, `NAV-A1`처럼 A가 붙으면 이 샘플에만 해당한다.
- 대괄호는 근거다. `[HIG 페이지]`는 `https://developer.apple.com/design/human-interface-guidelines/페이지`, `[샘플]`은 apple.com에서 뽑은 비공식 모음의 값. `[공통]`은 이 회사 문서에서 근거를 찾지 못해 다른 회사 가이드를 따른 것, `[제안]`은 우리가 정한 것이다.
- 규칙이 부딪히면 접근성 > 데이터 안전 > 사용 경험 > 모양 순으로 따른다. [제안]
- 실제 코드는 글자 크기를 rem으로 쓴다. 밝은 화면은 `colors`, 어두운 화면은 `colors.dark`의 같은 이름을 쓴다. [제안]
- 부품의 `height`는 가장 작은 높이다. 글은 위아래 가운데에 두고, 여러 줄이 되면 위아래 여백을 지키며 늘어난다. `button-x`는 버튼의 좌우 여백이다. [제안]

## Colors

- **COL-1** 색은 뜻으로 고른다. 같은 색을 서로 다른 뜻에 쓰지 않는다. [HIG color]
- **COL-2** 색만으로 상태를 알리지 않는다. 글자나 아이콘을 함께 둔다. [HIG accessibility]
- **COL-3** `error`는 오류와 삭제, `success`는 완료, `warning`은 주의에만 쓴다. [공통]
- **COL-4** 글자 대비는 4.5:1 이상으로 한다. 24px 이상이거나 19px 이상의 굵은 글자, 아이콘, 입력칸 테두리는 3:1 이상으로 한다. [HIG accessibility]
- **COL-A1** `primary`는 누를 수 있는 것과 선택된 것에만 쓴다. [HIG color]
- **COL-A2** 배경은 `background` → `background-grouped` → `surface`로 층을 나눈다. 회색 바탕 위에 흰 묶음을 올리는 방식이 기본이다. [HIG color]
- **COL-A3** 작은 글자는 대비 7:1을 목표로 한다. [HIG dark-mode]

`primary`의 밝은 값은 apple.com의 링크 파랑이다 [샘플]. Apple 시스템 파랑(#0088FF)은 흰 글자와 대비가 3.52:1이라 작은 글자 버튼에 쓰기 어렵다. 밝은 화면의 `error`, `success`, `warning`, `control-border`는 회색 바탕에서도 기준을 넘도록 시스템 색보다 어둡게 잡았다 [제안]. 어두운 화면의 상태 색은 Apple의 고대비 시스템 색이다 [HIG color]. Apple 앱을 만들 때는 이 값 대신 시스템 색 이름을 쓴다. Apple은 18pt부터 큰 글자로 보지만, 더 엄격한 웹 기준(24px)을 따른다 [제안].

## Typography

- **TYP-1** 본문은 17px이 기본이고, 어떤 글자도 11px보다 작게 쓰지 않는다. [HIG typography]
- **TYP-2** 글자를 200%까지 키워도 내용과 기능이 잘리지 않게 한다. 좁아지면 옆으로 놓인 것을 위아래로 쌓는다. [HIG accessibility, typography]
- **TYP-3** 크기, 굵기, 색으로 순서를 드러내고 글꼴 종류는 하나로 줄인다. [HIG typography]
- **TYP-4** 말줄임은 되도록 피하고, 줄였다면 전체를 볼 방법을 준다. [HIG typography]
- **TYP-A1** 400, 600, 700 굵기만 쓴다. 300 이하의 얇은 글자는 쓰지 않는다. [HIG typography] [제안]
- **TYP-A2** 한글 문단은 자간 0, 줄 높이 1.5로 둔다. 위 표의 줄 높이는 한두 줄짜리 화면 글자용이다. [제안]
- **TYP-A3** San Francisco 글꼴 파일을 웹에 올리지 않고 시스템 글꼴로 부른다. [제안]

글자 값은 iOS 기본 크기의 글자 표에서 옮겼다 [HIG typography].

## Layout

- **LAY-1** 중요한 것을 위쪽과 읽기 시작하는 쪽에 둔다. [HIG layout]
- **LAY-2** 관련된 것은 여백과 묶음으로 모으고 정렬을 맞춘다. [HIG layout]
- **LAY-3** 처음에는 꼭 필요한 것만 보이고, 나머지는 펼치거나 들어가서 보게 한다. [HIG layout]
- **LAY-4** 기기 이름이 아니라 쓸 수 있는 너비로 배치를 바꾼다. 좁아져도 기능은 없애지 않는다. [HIG layout]
- **LAY-5** 여백은 `spacing` 값만 쓴다. 모두 4의 배수다. [공통]
- **LAY-A1** 너비 기준: 600px 미만은 한 단과 하단 탭, 600~1023px은 접을 수 있는 사이드바, 1024px 이상은 사이드바와 내용을 나란히 둔다. [제안]
- **LAY-A2** 창 맨 아래에는 중요한 버튼이나 정보를 두지 않는다. 컴퓨터에서는 창 아래쪽이 화면 밖으로 나가기 쉽다. [HIG layout]

## Elevation & Depth

- **ELV-A1** 깊이는 배경 밝기 차이로 먼저 나타낸다. 그림자는 떠 있는 것(대화상자, 메뉴)에만 쓴다. [제안]
- **ELV-A2** 반투명 유리 효과(Liquid Glass)는 탭 막대, 도구 막대 같은 조작 층에만 쓴다. 목록, 카드, 본문에는 쓰지 않는다. [HIG materials]
- **ELV-A3** 투명도 줄이기를 켠 사람에게는 불투명한 `surface`로 바꾼다. [HIG materials] [제안]

## Shapes

- **SHP-1** 모서리는 `rounded` 값만 쓴다. 겹쳐 놓을 때 안쪽 모서리는 바깥쪽보다 크지 않게 한다. [공통]
- **SHP-A1** 버튼은 알약 모양(`full`), 입력칸은 `md`, 카드와 대화상자는 `lg`로 한다. [샘플] [제안]

## Motion & Micro-interaction

- **MOT-1** 움직임은 무엇이 어디서 왔고 무엇이 바뀌었는지 알려 줄 때만 쓴다. [HIG motion]
- **MOT-2** 움직임이 끝나기를 기다리게 하지 않는다. [HIG motion]
- **MOT-3** 동작 줄이기(`prefers-reduced-motion`)를 켜면 이동과 확대를 짧은 흐림 전환으로 바꾼다. [HIG accessibility]
- **MOT-4** 움직임으로만 전하는 정보가 없어야 한다. [HIG motion]
- **MOT-A1** 자주 하는 조작에는 움직임을 더하지 않는다. [HIG motion]

시간 값은 우리가 정했다 [제안]. 누름은 `state-change`, 나타남은 `surface-enter`, 사라짐은 `surface-exit`를 쓴다.

## Voice & Content Strategy

- **WRT-1** 짧고 쉬운 말로 쓴다. 빼도 뜻이 통하는 말은 뺀다. [HIG writing]
- **WRT-2** 버튼은 결과를 말하는 동사로 쓴다. `확인` 대신 `저장`, `삭제`, `보내기`. 링크에 `여기를 누르세요`를 쓰지 않는다. [HIG writing, alerts]
- **WRT-3** 같은 것은 늘 같은 말로 부른다. 용어 목록을 두고 맞춘다. [HIG writing]
- **WRT-4** 상황에 맞춰 말투를 바꾼다. 오류와 결제에서는 농담이나 `앗!` 같은 말을 쓰지 않는다. [HIG writing]
- **WRT-5** `우리`, `저희`를 주어로 쓰지 않는다. `저희가 불러오지 못했어요`보다 `내용을 불러올 수 없어요`. [HIG writing]
- **WRT-6** 한국어 화면은 해요체로 통일하고, 버튼은 `-하기` 없이 짧은 명사나 동사로 맞춘다. [제안]
- **WRT-A1** 화면 제목은 짧은 말로 쓰고 앱 이름을 제목으로 쓰지 않는다. [HIG toolbars]

## Components

- **CMP-1** 조작 요소는 기본, 올려놓음, 누름, 초점, 비활성, 처리 중 상태를 갖춘다. 누름과 초점 상태는 반드시 있어야 한다. [HIG buttons]
- **CMP-2** 누르는 영역은 44×44px을 기본으로 한다. 보이는 모양이 작아도 영역은 지킨다. [HIG accessibility]
- **CMP-3** 한 화면에서 채운 `primary` 버튼은 가장 중요한 행동 하나로 줄인다. [HIG buttons]
- **CMP-4** 삭제처럼 잃는 행동은 `button-destructive`로 구분하고, 처음 초점을 그 버튼에 두지 않는다. [HIG buttons]
- **CMP-A1** 나란한 버튼은 가장 많이 고를 것을 오른쪽에, 쌓을 때는 위에 둔다. 취소는 왼쪽이나 아래에 둔다. [HIG alerts]
- **CMP-A2** 차트는 핵심을 글로 먼저 말하고, 막대는 0에서 시작한다. 눌러야만 보이는 중요한 값이 없게 한다. [HIG charts]
- **CMP-A3** 여러 선택지의 버튼은 크기를 같게 하고 모양으로 추천을 구분한다. 삭제 버튼은 기본 버튼으로 삼지 않는다. [HIG buttons]

| 상황 | 쓸 것 | 쓰지 말 것 |
|---|---|---|
| 짧은 목록에서 하나 고르기 | 라디오, 5개를 넘으면 선택 목록 [HIG toggles] | 직접 입력 |
| 켜고 끄기 | 목록 행의 스위치, 폼 안의 체크박스 [HIG toggles] | 켜짐을 색으로만 표시 |
| 행동 뒤 2~3가지 선택 | 액션 시트, 취소 포함 4개까지 [HIG action-sheets] | 대화상자 |
| 짧은 곁가지 작업 | 시트 하나 [HIG sheets] | 시트 위에 또 시트 |
| 넓은 화면의 작은 추가 정보 | 팝오버 [HIG popovers] | 경고, 좁은 화면의 팝오버 |
| 글 중심 자료 | 목록이나 표, 열 제목은 명사로 [HIG lists-and-tables] | 카드 나열 |

## Navigation & Structure

- **NAV-1** 지금 어디에 있는지와 돌아가는 길이 늘 보이게 한다. [HIG toolbars]
- **NAV-2** 메뉴는 이동에만 쓰고 저장, 추가 같은 행동을 섞지 않는다. [HIG tab-bars]
- **NAV-3** 내용이 비어도 메뉴를 숨기거나 막지 않는다. 들어가면 왜 비었는지 알려 준다. [HIG tab-bars]
- **NAV-4** 검색은 지금 찾는 범위를 보여 준다. 결과가 없으면 다른 낱말이나 다음 할 일을 알려 준다. 최근 검색은 지울 수 있게 한다. [HIG searching]
- **NAV-5** 다시 열면 보던 자리에서 이어지게 한다. [HIG launching]
- **NAV-6** 화면을 덮는 창은 꼭 집중이 필요할 때만 쓴다. 제목과 닫는 방법을 두고, 창 위에 창을 겹치지 않는다. [HIG modality]
- **NAV-7** 첫 안내는 짧게 하고 건너뛸 수 있게 한다. 자세한 설명은 그 기능을 쓸 때 보여 준다. [HIG onboarding]
- **NAV-A1** 좁은 화면은 하단 탭 5개 이하에 아이콘과 글자를 함께 둔다. 넓은 화면은 사이드바로 바꾸고 두 단계까지만 보인다. [HIG tab-bars, sidebars]

## States & Feedback

모든 화면은 다섯 상태를 함께 설계한다: 불러오는 중, 비어 있음, 일부만 있음, 오류, 정상. [제안]

- **STA-1** 내용의 모양을 알면 자리 표시(skeleton)를 먼저 보여 주고, 기다리는 동안 다른 일을 할 수 있게 한다. [HIG loading]
- **STA-2** 끝을 알 수 있으면 진행률 막대, 모르면 도는 표시를 쓴다. 막대는 실제 진행과 맞춘다. [HIG progress-indicators]
- **STA-3** 멈춰도 괜찮은 작업에는 취소를 둔다. 멈추면 잃는 것이 있으면 먼저 알린다. [HIG progress-indicators]
- **STA-4** 빈 화면에는 비어 있는 이유와 다음에 할 일 하나를 둔다. [HIG writing]
- **STA-5** 상태는 해당 항목 가까이에 보여 준다. [HIG feedback]
- **STA-6** 저절로 사라지는 알림에 중요한 내용이나 꼭 눌러야 할 버튼을 담지 않는다. [HIG accessibility]
- **STA-7** 할 수 없는 명령은 왜 안 되는지, 어떻게 하면 되는지 알려 준다. [HIG feedback]
- **STA-8** 눌러서 시간이 걸리면 그 자리에 진행 표시를 두고 두 번 눌리지 않게 한다. [HIG buttons]
- **STA-A1** 성공 알림은 결제처럼 중요한 일에만 쓴다. [HIG feedback]
- **STA-A2** 알림은 시간이 지나 사라지게 하지 말고 사용자가 직접 닫게 한다. [HIG accessibility]

## Errors & Recovery

- **ERR-1** 오류를 알리기보다 먼저 막는다. [HIG writing]
- **ERR-2** 오류 글은 문제 바로 옆에 두고, 탓하지 않고, 고치는 방법을 말한다. `비밀번호가 너무 짧아요` 대신 `8자 이상으로 정해 주세요`. [HIG writing]
- **ERR-3** 오류 번호만 보여 주지 않는다. 무슨 일이 왜 생겼는지 먼저 쓴다. [HIG alerts]
- **ERR-4** 연결이 끊기면 저장해 둔 내용과 안내를 보여 주고, 입력하던 내용은 지킨다. [HIG alerts]
- **ERR-5** 되돌릴 수 있으면 묻지 말고 실행 취소를 준다. 되돌릴 수 없는 일에만 확인을 받는다. [HIG alerts, undo-and-redo]
- **ERR-6** 확인 창은 제목에 무엇을 잃는지 쓰고, 버튼은 `삭제`와 `취소`로 한다. `예`와 `아니요`를 쓰지 않는다. [HIG alerts]
- **ERR-7** 쓰던 내용이 있는 창을 닫으면 저장할지 묻는다. [HIG modality]
- **ERR-8** 실행 취소는 여러 번 되고, 바뀐 곳을 보여 준다. [HIG undo-and-redo]
- **ERR-A1** 앱을 열자마자 경고 창을 띄우지 않는다. [HIG alerts]

## Forms & Input

- **FRM-1** 꼭 필요한 것만 묻고, 이미 아는 것은 알맞은 기본값으로 채워 둔다. [HIG entering-data]
- **FRM-2** 입력칸마다 늘 보이는 이름표를 위에 둔다. 칸 안의 안내 글자는 예시로만 쓴다. 입력하면 사라지기 때문이다. [HIG writing, text-fields]
- **FRM-3** 직접 쓰기보다 고르기를 먼저 준다. [HIG entering-data]
- **FRM-4** 입력칸을 벗어날 때 바로 검사하고 그 자리에서 알린다. 쓰는 도중에는 오류를 띄우지 않는다. [HIG entering-data, text-fields]
- **FRM-5** 입력칸 너비는 들어갈 내용의 길이에 맞춘다. [HIG text-fields]
- **FRM-6** 숫자, 이메일, 전화에 맞는 키보드를 띄운다. 자동 채움과 붙여넣기를 막지 않는다. [HIG text-fields, entering-data]
- **FRM-7** 비밀번호는 가려서 받고 미리 채우지 않는다. 보이기 버튼을 둔다. [HIG entering-data]
- **FRM-8** 제출이 실패하면 무엇이 잘못됐는지 폼 위쪽과 해당 칸 옆에 함께 보이고, 입력한 값은 남겨 둔다. [공통]
- **FRM-A1** 꼭 필요한 값이 채워진 뒤에 `다음`을 켠다. 꺼져 있는 동안에는 무엇이 남았는지 글로 보여 준다. [HIG entering-data] [제안]

## Accessibility

- **ACC-1** 키보드만으로 모든 일을 할 수 있게 한다. 초점은 읽는 순서로 움직이고 눈에 띄게 보인다. [HIG accessibility, focus-and-selection]
- **ACC-2** 사용자가 움직이지 않았는데 초점을 옮기지 않는다. 창을 열 때는 창 안으로, 닫을 때는 연 자리로 보낸다. [HIG focus-and-selection]
- **ACC-3** 아이콘 버튼과 뜻이 있는 그림에는 읽어 줄 이름을 단다. 꾸밈 그림은 건너뛰게 한다. [HIG accessibility]
- **ACC-4** 밀기, 끌기로 하는 일은 버튼으로도 할 수 있게 한다. [HIG accessibility]
- **ACC-5** 누르는 요소 사이를 테두리가 있으면 약 12px, 없으면 약 24px 띄운다. [HIG accessibility]
- **ACC-6** 소리와 영상에는 찾기 쉬운 재생·멈춤 버튼을 둔다. 저절로 재생하지 않는 것을 기본으로 한다. [HIG accessibility]
- **ACC-7** 제목, 목록, 버튼은 HTML의 제 요소로 만든다. [공통]

## Dark Mode

- **DRK-1** 밝은 화면을 뒤집지 않고 `colors.dark` 값을 따로 쓴다. 두 화면에서 모두 대비를 확인한다. [HIG dark-mode]
- **DRK-2** 어두운 화면에서는 위에 떠 있는 층일수록 밝게 한다. [HIG dark-mode]
- **DRK-3** 흰 배경 그림은 어두운 화면에서 살짝 어둡게 한다. [HIG dark-mode]
- **DRK-A1** 기기 설정을 그대로 따르고, 앱 안에 따로 화면 모드 설정을 두지 않는다. [HIG dark-mode]

## Privacy & Permissions

- **PRV-1** 기능에 필요한 것만, 그 기능을 쓰는 순간에 요청한다. 시작하자마자 묻지 않는다. [HIG privacy]
- **PRV-2** 무엇을 왜 쓰는지 한 문장으로 말한다. 이유가 구체적이어야 한다. [HIG privacy]
- **PRV-3** 거절해도 나머지 기능은 쓸 수 있게 하고, 허락하도록 꾸미거나 조르지 않는다. [HIG privacy]
- **PRV-4** 로그인은 되도록 늦게 요구하고, 왜 필요한지 알려 준다. [HIG managing-accounts]
- **PRV-5** 계정 삭제를 쉽게 찾게 하고, 무엇이 지워지고 언제 끝나는지 알려 준다. [HIG managing-accounts]
- **PRV-6** 알림의 급한 정도를 부풀리지 않는다. 광고 알림은 따로 동의를 받고 앱 안에서 끌 수 있게 한다. [HIG managing-notifications]

## AI Features

- **AI-1** AI가 만든 내용과 AI가 움직이는 곳을 표시한다. 사람이 쓴 것처럼 보이게 하지 않는다. [HIG generative-ai]
- **AI-2** 할 수 있는 일과 못하는 일을 먼저 알리고, 시작하기 쉬운 예시를 준다. [HIG generative-ai]
- **AI-3** 결과 옆에 고치기, 다시 만들기, 되돌리기를 둔다. 고친 것이 반영됐음을 보여 준다. [HIG generative-ai]
- **AI-4** 삭제, 결제, 보내기처럼 되돌리기 어려운 일은 실행 전에 대상과 내용을 보여 주고 확인을 받는다. [HIG generative-ai]
- **AI-5** AI 결과가 틀릴 수 있다고 알린다. 틀리면 피해가 큰 곳에서는 근거를 함께 보여 주고 사람이 확인하게 한다. [HIG generative-ai]
- **AI-6** 기다리는 동안 실제로 하는 일을 말한다. `처리 중` 대신 `회의록에서 할 일을 찾는 중`. [HIG generative-ai]
- **AI-7** 거절하거나 실패하면 이유와 다시 해 볼 방법을 준다. [HIG generative-ai]
- **AI-8** 개인 정보를 쓰기 전에 허락을 받고, 무엇을 쓰고 기억하는지 밝히고, 그만둘 방법을 준다. [HIG generative-ai]
- **AI-9** AI를 쓰지 않거나 쓸 수 없어도 핵심 기능은 되게 한다. [HIG generative-ai]
- **AI-10** 의견 보내기는 선택으로 두고 흐름을 끊지 않는다. [HIG generative-ai]

## Do's and Don'ts

**꼭 할 것**

- 회색 바탕 위에 흰 묶음을 올리고, 나머지 버튼은 `button-secondary`나 글자 버튼으로 두기
- 화면마다 다섯 상태(불러오는 중, 빈 화면, 일부, 오류, 정상)를 함께 만들기
- 밝은 화면, 어두운 화면, 글자 200%, 키보드만 쓰기로 확인하기

**하지 말 것**

- apple.com 홍보 페이지의 큰 제목, 꽉 찬 사진, 한 줄 문구를 업무 화면에 옮기기
- 본문과 카드에 유리 효과 넣기
- `#7A7A7A` 같은 옅은 회색을 작은 글자에 쓰기(흰 바탕에서 4.29:1)
- SF Symbols를 앱 아이콘이나 로고로 쓰기 [HIG branding, sf-symbols]

**만든 뒤 검사**

1. 토큰에 없는 색, 크기, 모서리를 썼는가
2. 두 화면 모드의 글자 대비가 COL-4를 넘는가
3. 누르는 영역이 CMP-2를 지키는가
4. 다섯 상태와 ERR-2, ERR-5를 지켰는가
5. 키보드와 글자 200%에서 모든 일을 할 수 있는가
6. 어긴 규칙은 번호와 이유를 적었는가
