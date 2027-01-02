---
version: alpha
name: IBM Carbon 스타일 (UI+UX)
description: IBM Carbon Design System v11을 바탕으로 우리 말로 다시 쓴 디자인 표준. 화면 모양과 사용 경험 규칙을 한 파일에 담았다. 공식 파일이 아니다.
colors:
  primary: "#0F62FE"
  on-primary: "#FFFFFF"
  primary-pressed: "#002D9C"
  link: "#0F62FE"
  background: "#FFFFFF"
  background-grouped: "#F4F4F4"
  surface: "#FFFFFF"
  fill: "#393939"
  on-fill: "#FFFFFF"
  label: "#161616"
  label-secondary: "#525252"
  separator: "#C6C6C6"
  control-border: "#8D8D8D"
  error: "#DA1E28"
  on-error: "#FFFFFF"
  success: "#0E6027"
  warning: "#8E6A00"
  dark:
    primary: "#0F62FE"
    on-primary: "#FFFFFF"
    primary-pressed: "#002D9C"
    link: "#78A9FF"
    background: "#161616"
    background-grouped: "#161616"
    surface: "#262626"
    fill: "#6F6F6F"
    on-fill: "#FFFFFF"
    label: "#F4F4F4"
    label-secondary: "#C6C6C6"
    separator: "#525252"
    control-border: "#6F6F6F"
    error: "#FF8389"
    on-error: "#161616"
    success: "#42BE65"
    warning: "#F1C21B"
typography:
  large-title: { fontFamily: "IBM Plex Sans KR, IBM Plex Sans, Helvetica Neue, Arial, sans-serif", fontSize: 32px, fontWeight: 400, lineHeight: 40px }
  title-1: { fontFamily: "IBM Plex Sans KR, IBM Plex Sans, Helvetica Neue, Arial, sans-serif", fontSize: 28px, fontWeight: 400, lineHeight: 36px }
  title-2: { fontFamily: "IBM Plex Sans KR, IBM Plex Sans, Helvetica Neue, Arial, sans-serif", fontSize: 20px, fontWeight: 400, lineHeight: 28px }
  title-3: { fontFamily: "IBM Plex Sans KR, IBM Plex Sans, Helvetica Neue, Arial, sans-serif", fontSize: 16px, fontWeight: 600, lineHeight: 24px }
  headline: { fontFamily: "IBM Plex Sans KR, IBM Plex Sans, Helvetica Neue, Arial, sans-serif", fontSize: 14px, fontWeight: 600, lineHeight: 20px }
  body: { fontFamily: "IBM Plex Sans KR, IBM Plex Sans, Helvetica Neue, Arial, sans-serif", fontSize: 14px, fontWeight: 400, lineHeight: 20px }
  subhead: { fontFamily: "IBM Plex Sans KR, IBM Plex Sans, Helvetica Neue, Arial, sans-serif", fontSize: 14px, fontWeight: 400, lineHeight: 18px }
  button: { fontFamily: "IBM Plex Sans KR, IBM Plex Sans, Helvetica Neue, Arial, sans-serif", fontSize: 14px, fontWeight: 400, lineHeight: 18px }
  footnote: { fontFamily: "IBM Plex Sans KR, IBM Plex Sans, Helvetica Neue, Arial, sans-serif", fontSize: 12px, fontWeight: 400, lineHeight: 16px }
  caption: { fontFamily: "IBM Plex Sans KR, IBM Plex Sans, Helvetica Neue, Arial, sans-serif", fontSize: 12px, fontWeight: 400, lineHeight: 16px }
spacing: { xs: 4px, sm: 8px, md: 12px, lg: 16px, xl: 24px, xxl: 32px, section: 48px, control: 48px, field: 40px, target-min: 44px }
rounded: { none: 0px, full: 9999px }
motion:
  state-change: { duration: 70ms, delay: 0ms, timingFunction: "cubic-bezier(0.2, 0, 0.38, 0.9)" }
  surface-enter: { duration: 240ms, delay: 0ms, timingFunction: "cubic-bezier(0, 0, 0.38, 0.9)" }
  surface-exit: { duration: 110ms, delay: 0ms, timingFunction: "cubic-bezier(0.2, 0, 1, 0.9)" }
components:
  button-primary: { backgroundColor: "{colors.primary}", textColor: "{colors.on-primary}", typography: "{typography.button}", rounded: "{rounded.none}", padding: "{spacing.md} {spacing.lg}", height: "{spacing.control}" }
  button-primary-pressed: { backgroundColor: "{colors.primary-pressed}", textColor: "{colors.on-primary}" }
  button-secondary: { backgroundColor: "{colors.fill}", textColor: "{colors.on-fill}", typography: "{typography.button}", rounded: "{rounded.none}", padding: "{spacing.md} {spacing.lg}", height: "{spacing.control}" }
  button-destructive: { backgroundColor: "{colors.error}", textColor: "{colors.on-error}", typography: "{typography.button}", rounded: "{rounded.none}", padding: "{spacing.md} {spacing.lg}", height: "{spacing.control}" }
  text-link: { backgroundColor: "{colors.background}", textColor: "{colors.link}", typography: "{typography.body}" }
  text-field: { backgroundColor: "{colors.surface}", textColor: "{colors.label}", typography: "{typography.body}", rounded: "{rounded.none}", padding: "{spacing.sm} {spacing.lg}", height: "{spacing.field}" }
  field-hint: { backgroundColor: "{colors.surface}", textColor: "{colors.label-secondary}", typography: "{typography.footnote}" }
  field-error: { backgroundColor: "{colors.surface}", textColor: "{colors.error}", typography: "{typography.footnote}" }
  list-row: { backgroundColor: "{colors.surface}", textColor: "{colors.label}", typography: "{typography.body}", padding: "{spacing.sm} {spacing.lg}", height: "{spacing.target-min}" }
  card: { backgroundColor: "{colors.surface}", textColor: "{colors.label}", rounded: "{rounded.none}", padding: "{spacing.lg}" }
  status-success: { backgroundColor: "{colors.surface}", textColor: "{colors.success}", typography: "{typography.subhead}" }
  status-warning: { backgroundColor: "{colors.surface}", textColor: "{colors.warning}", typography: "{typography.subhead}" }
  dialog: { backgroundColor: "{colors.surface}", textColor: "{colors.label}", rounded: "{rounded.none}", padding: "{spacing.xl}", width: 320px }
---

# IBM Carbon 스타일 디자인 표준

## Overview

자료가 많은 업무 화면을 격자와 각진 모양으로 단단하게 정리한다. 회색 층으로 구역을 나누고 파랑은 행동에만 쓴다. 장식보다 읽기 쉬움과 예측 가능함이 먼저다. [Carbon elements/color/overview, elements/2x-grid/overview]

**이 파일을 읽는 법**

- 위쪽 값(토큰)이 기준이고, 아래 글은 그 값을 쓰는 이유와 방법이다. 코드에는 색 코드 대신 토큰 이름을 쓴다.
- 규칙 번호는 만들 때와 검사할 때 같은 이름으로 쓴다. `NAV-1`처럼 숫자만 있으면 네 회사 샘플이 같은 문장을 쓰는 공통 규칙이고, `NAV-I1`처럼 I가 붙으면 이 샘플에만 해당한다.
- 대괄호는 근거다. `[Carbon 경로]`는 `https://carbondesignsystem.com/경로/`. `[공통]`은 이 회사 문서에서 근거를 찾지 못해 다른 회사 가이드를 따른 것, `[제안]`은 우리가 정한 것이다.
- 규칙이 부딪히면 접근성 > 데이터 안전 > 사용 경험 > 모양 순으로 따른다. [제안]
- 실제 코드는 글자 크기를 rem으로 쓴다. 밝은 화면은 `colors`, 어두운 화면은 `colors.dark`의 같은 이름을 쓴다. [제안]
- 부품의 `height`는 가장 작은 높이다. 글은 위아래 가운데에 두고, 여러 줄이 되면 위아래 여백을 지키며 늘어난다. [제안]

## Colors

- **COL-1** 색은 뜻으로 고른다. 같은 색을 서로 다른 뜻에 쓰지 않는다. [Carbon elements/color/overview]
- **COL-2** 색만으로 상태를 알리지 않는다. 글자나 아이콘을 함께 둔다. [Carbon patterns/status-indicator-pattern]
- **COL-3** `error`는 오류와 삭제, `success`는 완료, `warning`은 주의에만 쓴다. [Carbon patterns/notification-pattern]
- **COL-4** 글자 대비는 4.5:1 이상으로 한다. 24px 이상이거나 19px 이상의 굵은 글자, 아이콘, 입력칸 테두리는 3:1 이상으로 한다. [Carbon guidelines/accessibility/color]
- **COL-I1** 회색이 바탕이고 파랑은 주요 행동에 쓴다. 색 코드 대신 쓰임 이름(토큰)으로 부른다. [Carbon elements/color/overview]
- **COL-I2** 밝은 화면은 흰색과 `#F4F4F4`를 번갈아 쌓고, 어두운 화면은 한 층 오를 때마다 한 단계 밝게 한다. [Carbon elements/color/overview]
- **COL-I3** Carbon의 완료 초록(#24A148)과 주의 노랑(#F1C21B)은 아이콘용이다. 글자에는 이 파일의 `success`, `warning`을 쓴다. [Carbon elements/color/tokens] [제안]
- **COL-I4** Carbon의 안내 글자 색(#A8A8A8)은 대비가 2.16:1이라 쓰지 않고 `label-secondary`로 바꾼다. [제안]

밝은 화면은 White, 어두운 화면은 Gray 100 테마의 값이다. `background-grouped`=layer-01, `surface`=layer-02(어두운 화면은 layer-01), `fill`=button-secondary, `label`=text-primary, `label-secondary`=text-secondary, `control-border`=border-strong-01 [Carbon elements/color/tokens]. `success`와 `warning`의 밝은 값은 글자로 읽히도록 더 어둡게 잡았다 [제안].

## Typography

- **TYP-1** 본문은 14px(긴 글은 16px)이 기본이고, 어떤 글자도 12px보다 작게 쓰지 않는다. [Carbon elements/typography/type-sets]
- **TYP-2** 글자를 200%까지 키워도 내용과 기능이 잘리지 않게 한다. 좁아지면 옆으로 놓인 것을 위아래로 쌓는다. [공통]
- **TYP-3** 크기, 굵기, 색으로 순서를 드러내고 글꼴 종류는 하나로 줄인다. [Carbon elements/typography/style-strategies]
- **TYP-4** 말줄임은 되도록 피하고, 줄였다면 전체를 볼 방법을 준다. [Carbon patterns/overflow-content]
- **TYP-I1** IBM Plex Sans를 쓴다. 큰 제목은 400, 작은 제목과 강조는 600으로 한다. 한글은 IBM Plex Sans KR로 맞춘다. [Carbon elements/typography/overview] [제안]

글자 값은 Carbon의 productive 글자 묶음이다 [Carbon elements/typography/type-sets].

## Layout

- **LAY-1** 중요한 것을 위쪽과 읽기 시작하는 쪽에 둔다. [공통]
- **LAY-2** 관련된 것은 여백과 묶음으로 모으고 정렬을 맞춘다. [Carbon patterns/forms-pattern]
- **LAY-3** 처음에는 꼭 필요한 것만 보이고, 나머지는 펼치거나 들어가서 보게 한다. [Carbon patterns/disclosures-pattern]
- **LAY-4** 기기 이름이 아니라 쓸 수 있는 너비로 배치를 바꾼다. 좁아져도 기능은 없애지 않는다. [Carbon elements/2x-grid/overview]
- **LAY-5** 여백은 `spacing` 값만 쓴다. 모두 4의 배수다. [Carbon elements/spacing/overview]
- **LAY-I1** 너비 기준: 320, 672, 1056, 1312, 1584px. 칸은 4, 8, 16개다. 2배수로 나누고 안쪽 여백은 16px로 한다. [Carbon elements/2x-grid/overview]

## Elevation & Depth

- **ELV-I1** 깊이는 그림자보다 층의 색으로 나타낸다. 그림자는 메뉴처럼 떠 있는 것에만 쓴다. [Carbon elements/color/overview, components/menu/style]

## Shapes

- **SHP-1** 모서리는 `rounded` 값만 쓴다. 겹쳐 놓을 때 안쪽 모서리는 바깥쪽보다 크지 않게 한다. [공통]
- **SHP-I1** 버튼, 입력칸, 카드, 대화상자는 각진 모서리(0)로 한다. 태그만 둥글게 한다. [제안]

## Motion & Micro-interaction

- **MOT-1** 움직임은 무엇이 어디서 왔고 무엇이 바뀌었는지 알려 줄 때만 쓴다. [Carbon elements/motion/overview]
- **MOT-2** 움직임이 끝나기를 기다리게 하지 않는다. [공통]
- **MOT-3** 동작 줄이기(`prefers-reduced-motion`)를 켜면 이동과 확대를 짧은 흐림 전환으로 바꾼다. [Carbon elements/motion/overview]
- **MOT-4** 움직임으로만 전하는 정보가 없어야 한다. [Carbon elements/motion/overview]
- **MOT-I1** 일하는 화면은 눈에 띄지 않는 움직임, 새 페이지 열기 같은 드문 순간에만 큰 움직임을 쓴다. [Carbon elements/motion/overview]

시간과 곡선은 Carbon의 토큰 값이다 [Carbon elements/motion/overview]. 누름은 `state-change`, 나타남은 `surface-enter`, 사라짐은 `surface-exit`를 쓴다.

## Voice & Content Strategy

- **WRT-1** 짧고 쉬운 말로 쓴다. 빼도 뜻이 통하는 말은 뺀다. [Carbon guidelines/content/writing-style]
- **WRT-2** 버튼은 결과를 말하는 동사로 쓴다. `확인` 대신 `저장`, `삭제`, `보내기`. 링크에 `여기를 누르세요`를 쓰지 않는다. [Carbon patterns/dialog-pattern]
- **WRT-3** 같은 것은 늘 같은 말로 부른다. 용어 목록을 두고 맞춘다. [Carbon guidelines/content/writing-style]
- **WRT-4** 상황에 맞춰 말투를 바꾼다. 오류와 결제에서는 농담이나 `앗!` 같은 말을 쓰지 않는다. [Carbon guidelines/content/writing-style]
- **WRT-5** `우리`, `저희`를 주어로 쓰지 않는다. `저희가 불러오지 못했어요`보다 `내용을 불러올 수 없어요`. [공통]
- **WRT-6** 한국어 화면은 해요체로 통일하고, 버튼은 `-하기` 없이 짧은 명사나 동사로 맞춘다. [제안]
- **WRT-I1** `부탁드립니다`, `감사합니다` 같은 인사말은 화면 글에서 뺀다. 오류 글은 폼에서 두 줄, 큰 창에서 세 줄을 넘지 않게 한다. [Carbon guidelines/content/writing-style, patterns/common-actions]

## Components

- **CMP-1** 조작 요소는 기본, 올려놓음, 누름, 초점, 비활성, 처리 중 상태를 갖춘다. 누름과 초점 상태는 반드시 있어야 한다. [Carbon components/button/style]
- **CMP-2** 누르는 영역은 44×44px을 기본으로 한다. 보이는 모양이 작아도 영역은 지킨다. [Carbon elements/icons/usage]
- **CMP-3** 한 화면에서 채운 `primary` 버튼은 가장 중요한 행동 하나로 줄인다. [Carbon components/button/usage]
- **CMP-4** 삭제처럼 잃는 행동은 `button-destructive`로 구분하고, 처음 초점을 그 버튼에 두지 않는다. [Carbon components/modal/accessibility]
- **CMP-I1** 대화상자와 단계형 화면은 주요 버튼을 오른쪽에, 페이지 안 폼은 왼쪽에 둔다. [Carbon patterns/forms-pattern, components/modal/usage]
- **CMP-I2** 버튼 높이는 48px, 입력칸은 40px이 기본이다. 좁은 곳에서는 32px까지 줄이되 CMP-2의 영역은 지킨다. 폼 버튼은 위가 아니라 아래에 둔다. [Carbon components/button/style, patterns/forms-pattern]
- **CMP-I3** 막대와 면적 차트는 0에서 시작한다. 차트 옆에 표로도 볼 수 있게 한다. [Carbon data-visualization/axes-and-labels, guidelines/accessibility/developers]
- **CMP-I4** 토글은 바로 적용되는 설정에만 쓴다. 저장해야 반영되면 체크박스를 쓴다. [Carbon components/toggle/usage]

| 상황 | 쓸 것 | 쓰지 말 것 |
|---|---|---|
| 폼이나 구역의 상태 | 그 자리 알림 [Carbon patterns/notification-pattern] | 토스트 |
| 제품 전체 공지 | 배너 [Carbon patterns/notification-pattern] | 대화상자 |
| 짧은 입력이나 확인 | 대화상자 [Carbon patterns/dialog-pattern] | 사용자가 부르지 않은 대화상자 |
| 되돌릴 수 없는 삭제 | 빨간 버튼의 위험 대화상자 [Carbon components/modal/usage] | 보통 대화상자 |
| 많은 자료 | 표와 거르기 [Carbon patterns/filtering] | 카드 나열 |

## Navigation & Structure

- **NAV-1** 지금 어디에 있는지와 돌아가는 길이 늘 보이게 한다. [Carbon patterns/global-header]
- **NAV-2** 메뉴는 이동에만 쓰고 저장, 추가 같은 행동을 섞지 않는다. [공통]
- **NAV-3** 내용이 비어도 메뉴를 숨기거나 막지 않는다. 들어가면 왜 비었는지 알려 준다. [공통]
- **NAV-4** 검색은 지금 찾는 범위를 보여 준다. 결과가 없으면 다른 낱말이나 다음 할 일을 알려 준다. 최근 검색은 지울 수 있게 한다. [Carbon patterns/search-pattern]
- **NAV-5** 다시 열면 보던 자리에서 이어지게 한다. [공통]
- **NAV-6** 화면을 덮는 창은 꼭 집중이 필요할 때만 쓴다. 제목과 닫는 방법을 두고, 창 위에 창을 겹치지 않는다. [Carbon patterns/dialog-pattern]
- **NAV-7** 첫 안내는 짧게 하고 건너뛸 수 있게 한다. 자세한 설명은 그 기능을 쓸 때 보여 준다. [Carbon patterns/empty-states-pattern]
- **NAV-I1** 제품 메뉴는 위쪽 머리말에, 두 번째 메뉴가 다섯 개를 넘으면 왼쪽 패널에 둔다. 왼쪽 패널은 두 단계까지, 그 아래는 페이지 안 탭으로 나눈다. [Carbon components/UI-shell-left-panel/usage]

## States & Feedback

모든 화면은 다섯 상태를 함께 설계한다: 불러오는 중, 비어 있음, 일부만 있음, 오류, 정상. [제안]

- **STA-1** 내용의 모양을 알면 자리 표시(skeleton)를 먼저 보여 주고, 기다리는 동안 다른 일을 할 수 있게 한다. [Carbon patterns/loading-pattern]
- **STA-2** 끝을 알 수 있으면 진행률 막대, 모르면 도는 표시를 쓴다. 막대는 실제 진행과 맞춘다. [Carbon patterns/loading-pattern]
- **STA-3** 멈춰도 괜찮은 작업에는 취소를 둔다. 멈추면 잃는 것이 있으면 먼저 알린다. [Carbon patterns/common-actions]
- **STA-4** 빈 화면에는 비어 있는 이유와 다음에 할 일 하나를 둔다. [Carbon patterns/empty-states-pattern]
- **STA-5** 상태는 해당 항목 가까이에 보여 준다. [Carbon patterns/notification-pattern]
- **STA-6** 저절로 사라지는 알림에 중요한 내용이나 꼭 눌러야 할 버튼을 담지 않는다. [Carbon patterns/notification-pattern]
- **STA-7** 할 수 없는 명령은 왜 안 되는지, 어떻게 하면 되는지 알려 준다. [Carbon patterns/disabled-states]
- **STA-8** 눌러서 시간이 걸리면 그 자리에 진행 표시를 두고 두 번 눌리지 않게 한다. [Carbon patterns/forms-pattern]
- **STA-I1** 자리 표시는 표, 카드 같은 그릇에만 쓴다. 버튼, 입력칸, 알림, 창 자체에는 쓰지 않는다. [Carbon patterns/loading-pattern]
- **STA-I2** 알림은 세기로 고른다: 그 자리 알림(남음) → 토스트(버튼이 없을 때만 사라짐) → 배너 → 대화상자. [Carbon patterns/notification-pattern]
- **STA-I3** 쓸 수 없는 것을 셋으로 나눈다: 잠시 안 됨은 비활성, 읽을 필요가 있으면 읽기 전용, 권한이 없으면 숨김. [Carbon patterns/disabled-states]
- **STA-I4** 빈 화면 제목은 긍정으로 쓴다. `자료가 없어요`보다 `자료를 추가해 시작하세요`. [Carbon patterns/empty-states-pattern]

## Errors & Recovery

- **ERR-1** 오류를 알리기보다 먼저 막는다. [Carbon patterns/forms-pattern]
- **ERR-2** 오류 글은 문제 바로 옆에 두고, 탓하지 않고, 고치는 방법을 말한다. `비밀번호가 너무 짧아요` 대신 `8자 이상으로 정해 주세요`. [Carbon patterns/forms-pattern]
- **ERR-3** 오류 번호만 보여 주지 않는다. 무슨 일이 왜 생겼는지 먼저 쓴다. [Carbon patterns/common-actions]
- **ERR-4** 연결이 끊기면 저장해 둔 내용과 안내를 보여 주고, 입력하던 내용은 지킨다. [공통]
- **ERR-5** 되돌릴 수 있으면 묻지 말고 실행 취소를 준다. 되돌릴 수 없는 일에만 확인을 받는다. [Carbon patterns/common-actions]
- **ERR-6** 확인 창은 제목에 무엇을 잃는지 쓰고, 버튼은 `삭제`와 `취소`로 한다. `예`와 `아니요`를 쓰지 않는다. [Carbon patterns/dialog-pattern]
- **ERR-7** 쓰던 내용이 있는 창을 닫으면 저장할지 묻는다. [Carbon patterns/dialog-pattern]
- **ERR-8** 실행 취소는 여러 번 되고, 바뀐 곳을 보여 준다. [공통]
- **ERR-I1** 삭제는 세 단계로 나눈다: 쉽게 되돌리면 바로, 되돌릴 수 없으면 확인, 피해가 크면 이름을 직접 입력하게 한다. [Carbon patterns/common-actions]

## Forms & Input

- **FRM-1** 꼭 필요한 것만 묻고, 이미 아는 것은 알맞은 기본값으로 채워 둔다. [Carbon patterns/forms-pattern]
- **FRM-2** 입력칸마다 늘 보이는 이름표를 위에 둔다. 칸 안의 안내 글자는 예시로만 쓴다. 입력하면 사라지기 때문이다. [Carbon patterns/forms-pattern]
- **FRM-3** 직접 쓰기보다 고르기를 먼저 준다. [Carbon patterns/forms-pattern]
- **FRM-4** 입력칸을 벗어날 때 바로 검사하고 그 자리에서 알린다. 쓰는 도중에는 오류를 띄우지 않는다. [Carbon patterns/forms-pattern]
- **FRM-5** 입력칸 너비는 들어갈 내용의 길이에 맞춘다. [Carbon patterns/forms-pattern]
- **FRM-6** 숫자, 이메일, 전화에 맞는 키보드를 띄운다. 자동 채움과 붙여넣기를 막지 않는다. [Carbon patterns/forms-pattern]
- **FRM-7** 비밀번호는 가려서 받고 미리 채우지 않는다. 보이기 버튼을 둔다. [Carbon patterns/forms-pattern]
- **FRM-8** 제출이 실패하면 무엇이 잘못됐는지 폼 위쪽과 해당 칸 옆에 함께 보이고, 입력한 값은 남겨 둔다. [Carbon patterns/forms-pattern]
- **FRM-I1** 짧은 폼은 조건이 찰 때까지 제출 버튼을 꺼 두고, 긴 폼은 켜 둔다. 긴 폼에서는 오류와 버튼이 한 화면에 안 보일 수 있다. [Carbon patterns/forms-pattern]
- **FRM-I2** 대부분 필수면 `(선택)`만, 대부분 선택이면 `(필수)`만 표시한다. 제품 전체에서 한 방식으로 맞춘다. [Carbon patterns/forms-pattern]
- **FRM-I3** 입력칸 사이는 32px, 좁으면 24px이나 16px로 둔다. [Carbon patterns/forms-pattern]

## Accessibility

- **ACC-1** 키보드만으로 모든 일을 할 수 있게 한다. 초점은 읽는 순서로 움직이고 눈에 띄게 보인다. [Carbon guidelines/accessibility/keyboard]
- **ACC-2** 사용자가 움직이지 않았는데 초점을 옮기지 않는다. 창을 열 때는 창 안으로, 닫을 때는 연 자리로 보낸다. [Carbon components/modal/accessibility]
- **ACC-3** 아이콘 버튼과 뜻이 있는 그림에는 읽어 줄 이름을 단다. 꾸밈 그림은 건너뛰게 한다. [Carbon guidelines/accessibility/developers]
- **ACC-4** 밀기, 끌기로 하는 일은 버튼으로도 할 수 있게 한다. [공통]
- **ACC-5** 누르는 요소 사이를 잘못 누르지 않을 만큼 8px 이상 띄운다. [공통]
- **ACC-6** 소리와 영상에는 찾기 쉬운 재생·멈춤 버튼을 둔다. 저절로 재생하지 않는 것을 기본으로 한다. [Carbon guidelines/accessibility/overview]
- **ACC-7** 제목, 목록, 버튼은 HTML의 제 요소로 만든다. [Carbon guidelines/accessibility/keyboard]

## Dark Mode

- **DRK-1** 밝은 화면을 뒤집지 않고 `colors.dark` 값을 따로 쓴다. 두 화면에서 모두 대비를 확인한다. [Carbon elements/color/overview]
- **DRK-2** 어두운 화면에서는 위에 떠 있는 층일수록 밝게 한다. [Carbon elements/color/overview]
- **DRK-3** 흰 배경 그림은 어두운 화면에서 살짝 어둡게 한다. [공통]
- **DRK-I1** 밝게와 어둡게를 고를 수 있게 하고, 처음에는 기기 설정을 따른다. [Carbon elements/color/usage]

## Privacy & Permissions

- **PRV-1** 기능에 필요한 것만, 그 기능을 쓰는 순간에 요청한다. 시작하자마자 묻지 않는다. [공통]
- **PRV-2** 무엇을 왜 쓰는지 한 문장으로 말한다. 이유가 구체적이어야 한다. [공통]
- **PRV-3** 거절해도 나머지 기능은 쓸 수 있게 하고, 허락하도록 꾸미거나 조르지 않는다. [공통]
- **PRV-4** 로그인은 되도록 늦게 요구하고, 왜 필요한지 알려 준다. [공통]
- **PRV-5** 계정 삭제를 쉽게 찾게 하고, 무엇이 지워지고 언제 끝나는지 알려 준다. [공통]
- **PRV-6** 알림의 급한 정도를 부풀리지 않는다. 광고 알림은 따로 동의를 받고 앱 안에서 끌 수 있게 한다. [공통]

## AI Features

- **AI-1** AI가 만든 내용과 AI가 움직이는 곳을 표시한다. 사람이 쓴 것처럼 보이게 하지 않는다. [Carbon guidelines/carbon-for-ai]
- **AI-2** 할 수 있는 일과 못하는 일을 먼저 알리고, 시작하기 쉬운 예시를 준다. [공통]
- **AI-3** 결과 옆에 고치기, 다시 만들기, 되돌리기를 둔다. 고친 것이 반영됐음을 보여 준다. [Carbon guidelines/carbon-for-ai]
- **AI-4** 삭제, 결제, 보내기처럼 되돌리기 어려운 일은 실행 전에 대상과 내용을 보여 주고 확인을 받는다. [공통]
- **AI-5** AI 결과가 틀릴 수 있다고 알린다. 틀리면 피해가 큰 곳에서는 근거를 함께 보여 주고 사람이 확인하게 한다. [Carbon guidelines/carbon-for-ai]
- **AI-6** 기다리는 동안 실제로 하는 일을 말한다. `처리 중` 대신 `회의록에서 할 일을 찾는 중`. [공통]
- **AI-7** 거절하거나 실패하면 이유와 다시 해 볼 방법을 준다. [공통]
- **AI-8** 개인 정보를 쓰기 전에 허락을 받고, 무엇을 쓰고 기억하는지 밝히고, 그만둘 방법을 준다. [공통]
- **AI-9** AI를 쓰지 않거나 쓸 수 없어도 핵심 기능은 되게 한다. [공통]
- **AI-10** 의견 보내기는 선택으로 두고 흐름을 끊지 않는다. [공통]
- **AI-I1** AI가 만든 곳마다 같은 `AI` 이름표를 붙이고, 누르면 짧은 설명이 열리게 한다. AI용 빛 효과는 꾸밈으로 쓰지 않는다. [Carbon guidelines/carbon-for-ai]
- **AI-I2** 사람이 고치면 AI 표시를 빼고, `AI 값으로 되돌리기`를 남긴다. [Carbon guidelines/carbon-for-ai]

## Do's and Don'ts

**꼭 할 것**

- 흰 바탕과 회색 층을 번갈아 쌓고, 16px 안쪽 여백과 격자에 맞추기
- 화면마다 다섯 상태(불러오는 중, 빈 화면, 일부, 오류, 정상)를 함께 만들기
- 밝은 화면, 어두운 화면, 글자 200%, 키보드만 쓰기로 확인하기

**하지 말 것**

- 모서리를 둥글리거나 카드에 그림자 넣기
- 밝은 화면의 노랑(#F1C21B)을 글자색으로 쓰기
- 버튼이 있는 토스트를 저절로 사라지게 하기
- AI용 빛 효과를 꾸밈으로 쓰기

**만든 뒤 검사**

1. 토큰에 없는 색, 크기, 모서리를 썼는가
2. 두 화면 모드의 글자 대비가 COL-4를 넘는가
3. 누르는 영역이 CMP-2를 지키는가
4. 다섯 상태와 ERR-2, ERR-5를 지켰는가
5. 키보드와 글자 200%에서 모든 일을 할 수 있는가
6. 어긴 규칙은 번호와 이유를 적었는가
