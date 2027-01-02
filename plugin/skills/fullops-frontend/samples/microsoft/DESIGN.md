---
version: alpha
name: Microsoft Fluent 2 스타일 (UI+UX)
description: Microsoft Fluent 2와 Microsoft Learn을 바탕으로 우리 말로 다시 쓴 디자인 표준. 화면 모양과 사용 경험 규칙을 한 파일에 담았다. 공식 파일이 아니다.
colors:
  primary: "#0F6CBD"
  on-primary: "#FFFFFF"
  primary-pressed: "#0C3B5E"
  link: "#115EA3"
  background: "#FFFFFF"
  background-grouped: "#F5F5F5"
  surface: "#FFFFFF"
  fill: "#EBEBEB"
  on-fill: "#242424"
  label: "#242424"
  label-secondary: "#616161"
  separator: "#E0E0E0"
  control-border: "#616161"
  error: "#B10E1C"
  on-error: "#FFFFFF"
  success: "#0E700E"
  warning: "#BC4B09"
  dark:
    primary: "#115EA3"
    on-primary: "#FFFFFF"
    primary-pressed: "#0C3B5E"
    link: "#479EF5"
    background: "#1F1F1F"
    background-grouped: "#141414"
    surface: "#292929"
    fill: "#383838"
    on-fill: "#FFFFFF"
    label: "#FFFFFF"
    label-secondary: "#ADADAD"
    separator: "#525252"
    control-border: "#ADADAD"
    error: "#EEACB2"
    on-error: "#3B0509"
    success: "#54B054"
    warning: "#FAA06B"
typography:
  large-title: { fontFamily: "Segoe UI, Malgun Gothic, Apple SD Gothic Neo, system-ui, sans-serif", fontSize: 32px, fontWeight: 600, lineHeight: 40px }
  title-1: { fontFamily: "Segoe UI, Malgun Gothic, Apple SD Gothic Neo, system-ui, sans-serif", fontSize: 28px, fontWeight: 600, lineHeight: 36px }
  title-2: { fontFamily: "Segoe UI, Malgun Gothic, Apple SD Gothic Neo, system-ui, sans-serif", fontSize: 24px, fontWeight: 600, lineHeight: 32px }
  title-3: { fontFamily: "Segoe UI, Malgun Gothic, Apple SD Gothic Neo, system-ui, sans-serif", fontSize: 20px, fontWeight: 600, lineHeight: 28px }
  headline: { fontFamily: "Segoe UI, Malgun Gothic, Apple SD Gothic Neo, system-ui, sans-serif", fontSize: 16px, fontWeight: 600, lineHeight: 22px }
  body: { fontFamily: "Segoe UI, Malgun Gothic, Apple SD Gothic Neo, system-ui, sans-serif", fontSize: 14px, fontWeight: 400, lineHeight: 20px }
  subhead: { fontFamily: "Segoe UI, Malgun Gothic, Apple SD Gothic Neo, system-ui, sans-serif", fontSize: 14px, fontWeight: 400, lineHeight: 20px }
  button: { fontFamily: "Segoe UI, Malgun Gothic, Apple SD Gothic Neo, system-ui, sans-serif", fontSize: 14px, fontWeight: 600, lineHeight: 20px }
  footnote: { fontFamily: "Segoe UI, Malgun Gothic, Apple SD Gothic Neo, system-ui, sans-serif", fontSize: 12px, fontWeight: 400, lineHeight: 16px }
  caption: { fontFamily: "Segoe UI, Malgun Gothic, Apple SD Gothic Neo, system-ui, sans-serif", fontSize: 12px, fontWeight: 400, lineHeight: 16px }
spacing: { xs: 4px, sm: 8px, md: 12px, lg: 16px, xl: 24px, xxl: 32px, section: 48px, control: 32px, field: 32px, target-min: 44px }
rounded: { sm: 2px, md: 4px, lg: 8px, full: 9999px }
motion:
  state-change: { duration: 100ms, delay: 0ms, timingFunction: "cubic-bezier(0.33, 0, 0.67, 1)" }
  surface-enter: { duration: 250ms, delay: 0ms, timingFunction: "cubic-bezier(0, 0, 0, 1)" }
  surface-exit: { duration: 150ms, delay: 0ms, timingFunction: "cubic-bezier(0.8, 0, 0.78, 1)" }
components:
  button-primary: { backgroundColor: "{colors.primary}", textColor: "{colors.on-primary}", typography: "{typography.button}", rounded: "{rounded.md}", padding: "{spacing.xs} {spacing.md}", height: "{spacing.control}" }
  button-primary-pressed: { backgroundColor: "{colors.primary-pressed}", textColor: "{colors.on-primary}" }
  button-secondary: { backgroundColor: "{colors.fill}", textColor: "{colors.on-fill}", typography: "{typography.button}", rounded: "{rounded.md}", padding: "{spacing.xs} {spacing.md}", height: "{spacing.control}" }
  button-destructive: { backgroundColor: "{colors.error}", textColor: "{colors.on-error}", typography: "{typography.button}", rounded: "{rounded.md}", padding: "{spacing.xs} {spacing.md}", height: "{spacing.control}" }
  text-link: { backgroundColor: "{colors.background}", textColor: "{colors.link}", typography: "{typography.body}" }
  text-field: { backgroundColor: "{colors.surface}", textColor: "{colors.label}", typography: "{typography.body}", rounded: "{rounded.md}", padding: "{spacing.xs} {spacing.md}", height: "{spacing.field}" }
  field-hint: { backgroundColor: "{colors.surface}", textColor: "{colors.label-secondary}", typography: "{typography.footnote}" }
  field-error: { backgroundColor: "{colors.surface}", textColor: "{colors.error}", typography: "{typography.footnote}" }
  list-row: { backgroundColor: "{colors.surface}", textColor: "{colors.label}", typography: "{typography.body}", padding: "{spacing.sm} {spacing.lg}", height: "{spacing.target-min}" }
  card: { backgroundColor: "{colors.surface}", textColor: "{colors.label}", rounded: "{rounded.md}", padding: "{spacing.lg}" }
  status-success: { backgroundColor: "{colors.surface}", textColor: "{colors.success}", typography: "{typography.subhead}" }
  status-warning: { backgroundColor: "{colors.surface}", textColor: "{colors.warning}", typography: "{typography.subhead}" }
  dialog: { backgroundColor: "{colors.surface}", textColor: "{colors.label}", rounded: "{rounded.lg}", padding: "{spacing.xl}", width: 320px }
---

# Microsoft Fluent 2 스타일 디자인 표준

## Overview

많은 정보를 차분하게 다루는 업무 화면에 맞는다. 회색 바탕에 브랜드색을 아껴 쓰고, 컨트롤은 작고 촘촘하게, 깊이는 그림자로 나타낸다. 움직임은 기능적이고 자연스럽고 일관되게 한다. [Fluent color, elevation, motion]

**이 파일을 읽는 법**

- 위쪽 값(토큰)이 기준이고, 아래 글은 그 값을 쓰는 이유와 방법이다. 코드에는 색 코드 대신 토큰 이름을 쓴다.
- 규칙 번호는 만들 때와 검사할 때 같은 이름으로 쓴다. `NAV-1`처럼 숫자만 있으면 네 회사 샘플이 같은 문장을 쓰는 공통 규칙이고, `NAV-M1`처럼 M이 붙으면 이 샘플에만 해당한다.
- 대괄호는 근거다. `[Fluent 이름]`은 `https://fluent2.microsoft.design`의 기본 쪽이나 웹 부품의 사용 쪽, `[Learn 이름]`은 `learn.microsoft.com`, `[HAX 번호]`는 사람과 AI 상호작용 지침 18개의 번호이며 전체 주소는 옆의 `sources.md`에 있다. `[공통]`은 이 회사 문서에서 근거를 찾지 못해 다른 회사 가이드를 따른 것, `[제안]`은 우리가 정한 것이다.
- 규칙이 부딪히면 접근성 > 데이터 안전 > 사용 경험 > 모양 순으로 따른다. [제안]
- 실제 코드는 글자 크기를 rem으로 쓴다. 밝은 화면은 `colors`, 어두운 화면은 `colors.dark`의 같은 이름을 쓴다. [제안]
- 부품의 `height`는 가장 작은 높이다. 글은 위아래 가운데에 두고, 여러 줄이 되면 위아래 여백을 지키며 늘어난다. [제안]

## Colors

- **COL-1** 색은 뜻으로 고른다. 같은 색을 서로 다른 뜻에 쓰지 않는다. [Fluent color]
- **COL-2** 색만으로 상태를 알리지 않는다. 글자나 아이콘을 함께 둔다. [Fluent color]
- **COL-3** `error`는 오류와 삭제, `success`는 완료, `warning`은 주의에만 쓴다. [Fluent color]
- **COL-4** 글자 대비는 4.5:1 이상으로 한다. 24px 이상이거나 19px 이상의 굵은 글자, 아이콘, 입력칸 테두리는 3:1 이상으로 한다. [Fluent accessibility]
- **COL-M1** 브랜드색은 주요 버튼, 행동 유도, 선택된 상태에 쓴다. 넓은 면에 칠하지 않는다. [Fluent color]
- **COL-M2** 웹에서는 올려놓음, 누름으로 갈수록 색이 어두워진다. 초점은 색을 바꾸지 않고 테두리를 두껍게 한다. [Fluent color]
- **COL-M3** 글자색 `link`와 버튼색 `primary`를 바꿔 쓰지 않는다. 어두운 화면에서 값이 다르다. [Fluent design-tokens]

Fluent 웹의 기본 테마 값이다. `primary`=BrandBackground, `link`=BrandForegroundLink, `background-grouped`=NeutralBackground3, `label`=NeutralForeground1, `label-secondary`=NeutralForeground3, `control-border`=NeutralStrokeAccessible [Fluent design-tokens]. 어두운 화면의 `error`는 기본 위험 글자색(#DC626D)이 바탕과 4.16:1이라 한 단계 밝은 공식 값을 골랐다 [제안].

## Typography

- **TYP-1** 본문은 14px이 기본이고, 어떤 글자도 12px보다 작게 쓰지 않는다. [Fluent typography; Learn typography]
- **TYP-2** 글자를 200%까지 키워도 내용과 기능이 잘리지 않게 한다. 좁아지면 옆으로 놓인 것을 위아래로 쌓는다. [Fluent accessibility]
- **TYP-3** 크기, 굵기, 색으로 순서를 드러내고 글꼴 종류는 하나로 줄인다. [Fluent typography]
- **TYP-4** 말줄임은 되도록 피하고, 줄였다면 전체를 볼 방법을 준다. [Learn typography]
- **TYP-M1** 400은 대부분의 글, 600은 제목과 강조에 쓴다. 기울임과 전부 대문자는 쓰지 않는다. [Fluent typography; Learn typography]
- **TYP-M2** Fluent 웹에는 10px 글자가 있지만 한글 화면에서는 12px을 최소로 한다. Windows 기준과 같다. [Learn typography] [제안]

글자 값은 Fluent 웹의 글자 표다 [Fluent typography]. 본문이 14px이므로 긴 한글 글은 16/24px로 키운다 [제안].

## Layout

- **LAY-1** 중요한 것을 위쪽과 읽기 시작하는 쪽에 둔다. [Fluent layout; Learn powerbi-tips]
- **LAY-2** 관련된 것은 여백과 묶음으로 모으고 정렬을 맞춘다. [Fluent layout]
- **LAY-3** 처음에는 꼭 필요한 것만 보이고, 나머지는 펼치거나 들어가서 보게 한다. [Learn interaction-design]
- **LAY-4** 기기 이름이 아니라 쓸 수 있는 너비로 배치를 바꾼다. 좁아져도 기능은 없애지 않는다. [Learn breakpoints]
- **LAY-5** 여백은 `spacing` 값만 쓴다. 모두 4의 배수다. [Fluent layout]
- **LAY-M1** 너비 기준: 480, 640, 1024, 1366, 1920px. 320px 너비까지 가로 스크롤 없이 보이게 한다. [Fluent layout, accessibility]
- **LAY-M2** 여백으로 묶었다면 구분선을 또 긋지 않는다. [Fluent layout]

## Elevation & Depth

- **ELV-M1** 깊이는 그림자로 나타낸다. 카드 4, 툴팁과 명령 막대 8, 팝오버 16, 대화상자 64. 방향은 한 광원에서 온 것처럼 맞춘다. [Fluent elevation]
- **ELV-M2** 반투명(Acrylic)은 잠깐 떴다 사라지는 메뉴에만 쓰고, 투명 효과를 끈 사람에게는 단색으로 보인다. [Learn materials, acrylic]

## Shapes

- **SHP-1** 모서리는 `rounded` 값만 쓴다. 겹쳐 놓을 때 안쪽 모서리는 바깥쪽보다 크지 않게 한다. [Fluent shapes]
- **SHP-M1** 버튼, 입력칸, 카드는 `md`(4px), 대화상자는 `lg`(8px), 사람 사진만 원형으로 한다. 화면 끝에 닿는 변은 둥글리지 않는다. [Fluent shapes]

## Motion & Micro-interaction

- **MOT-1** 움직임은 무엇이 어디서 왔고 무엇이 바뀌었는지 알려 줄 때만 쓴다. [Fluent motion]
- **MOT-2** 움직임이 끝나기를 기다리게 하지 않는다. [Fluent motion]
- **MOT-3** 동작 줄이기(`prefers-reduced-motion`)를 켜면 이동과 확대를 짧은 흐림 전환으로 바꾼다. [Fluent motion]
- **MOT-4** 움직임으로만 전하는 정보가 없어야 한다. [Fluent motion]
- **MOT-M1** 큰 화면 사이를 옮길 때는 큰 요소를 밀지 않고 짧은 흐림 전환을 쓴다. [Fluent motion]

시간과 곡선은 Fluent의 토큰 값이고, 어디에 쓸지는 우리가 정했다 [Fluent design-tokens] [제안]. 누름은 `state-change`, 나타남은 `surface-enter`, 사라짐은 `surface-exit`를 쓴다.

## Voice & Content Strategy

- **WRT-1** 짧고 쉬운 말로 쓴다. 빼도 뜻이 통하는 말은 뺀다. [Fluent content-design]
- **WRT-2** 버튼은 결과를 말하는 동사로 쓴다. `확인` 대신 `저장`, `삭제`, `보내기`. 링크에 `여기를 누르세요`를 쓰지 않는다. [Fluent button; Fluent link]
- **WRT-3** 같은 것은 늘 같은 말로 부른다. 용어 목록을 두고 맞춘다. [Learn ui-content]
- **WRT-4** 상황에 맞춰 말투를 바꾼다. 오류와 결제에서는 농담이나 `앗!` 같은 말을 쓰지 않는다. [Learn error-handling]
- **WRT-5** `우리`, `저희`를 주어로 쓰지 않는다. `저희가 불러오지 못했어요`보다 `내용을 불러올 수 없어요`. [Fluent content-design]
- **WRT-6** 한국어 화면은 해요체로 통일하고, 버튼은 `-하기` 없이 짧은 명사나 동사로 맞춘다. [제안]
- **WRT-M1** 버튼 말을 구분한다: `취소`는 바꾼 것을 버림, `닫기`는 영향 없이 닫음, `저장`은 직접 저장해야 할 때. 단계는 `다음`과 `이전`을 쓴다. [Fluent button]
- **WRT-M2** 제목, 버튼, 이름표 끝에 마침표를 찍지 않는다. `위`, `왼쪽` 같은 방향 말 대신 이름으로 가리킨다. [Fluent content-design]

## Components

- **CMP-1** 조작 요소는 기본, 올려놓음, 누름, 초점, 비활성, 처리 중 상태를 갖춘다. 누름과 초점 상태는 반드시 있어야 한다. [Fluent color]
- **CMP-2** 누르는 영역은 44×44px을 기본으로 한다. 보이는 모양이 작아도 영역은 지킨다. [Fluent layout]
- **CMP-3** 한 화면에서 채운 `primary` 버튼은 가장 중요한 행동 하나로 줄인다. [Fluent button]
- **CMP-4** 삭제처럼 잃는 행동은 `button-destructive`로 구분하고, 처음 초점을 그 버튼에 두지 않는다. [Learn keyboard]
- **CMP-M1** 가장 중요한 버튼을 왼쪽에, 취소는 오른쪽에 둔다. 좁은 화면에서는 위에서부터 쌓는다. [Fluent button, drawer; Learn dialogs]
- **CMP-M2** 컨트롤의 보이는 높이는 32px이 기본이다. 터치 화면에서는 여백을 더해 CMP-2의 영역을 채운다. [Fluent layout] [제안]
- **CMP-M3** 라디오는 5개, 체크박스는 7개까지. 넘으면 드롭다운이나 콤보박스를 쓴다. 바로 적용되면 스위치, 제출해야 하면 체크박스다. [Fluent radiogroup, checkbox, switch]
- **CMP-M4** 메뉴에서 자주 쓰는 행동은 위에, 위험한 행동은 맨 아래에 둔다. [Fluent menu]

| 상황 | 쓸 것 | 쓰지 말 것 |
|---|---|---|
| 페이지나 구역의 상태 | 메시지 막대 [Fluent messagebar] | 토스트 |
| 가벼운 결과 알림 | 토스트 [Fluent toast] | 대화상자 |
| 곁가지 작업 | 서랍 하나 [Fluent drawer] | 서랍 여러 개 |
| 이름 없는 아이콘 설명 | 툴팁 [Fluent tooltip] | 툴팁에만 둔 꼭 필요한 정보 |
| 같은 자료의 갈래 | 탭 [Fluent tablist] | 이동이나 행동을 하는 탭 |

## Navigation & Structure

- **NAV-1** 지금 어디에 있는지와 돌아가는 길이 늘 보이게 한다. [Fluent nav; Learn navigation]
- **NAV-2** 메뉴는 이동에만 쓰고 저장, 추가 같은 행동을 섞지 않는다. [Fluent tablist]
- **NAV-3** 내용이 비어도 메뉴를 숨기거나 막지 않는다. 들어가면 왜 비었는지 알려 준다. [공통]
- **NAV-4** 검색은 지금 찾는 범위를 보여 준다. 결과가 없으면 다른 낱말이나 다음 할 일을 알려 준다. 최근 검색은 지울 수 있게 한다. [Fluent searchbox]
- **NAV-5** 다시 열면 보던 자리에서 이어지게 한다. [Learn best-practices]
- **NAV-6** 화면을 덮는 창은 꼭 집중이 필요할 때만 쓴다. 제목과 닫는 방법을 두고, 창 위에 창을 겹치지 않는다. [Fluent dialog]
- **NAV-7** 첫 안내는 짧게 하고 건너뛸 수 있게 한다. 자세한 설명은 그 기능을 쓸 때 보여 준다. [Fluent onboarding]
- **NAV-M1** 641px 이상은 옆 메뉴(260px)를 붙여 두고, 640px 이하는 메뉴 버튼으로 여는 서랍으로 바꾼다. 두 단계까지만 둔다. [Fluent nav]
- **NAV-M2** 두 단계보다 깊으면 경로(빵부스러기)를 보여 준다. 방문 기록이 아니라 구조를 보인다. [Learn navigation; Fluent breadcrumb]

## States & Feedback

모든 화면은 다섯 상태를 함께 설계한다: 불러오는 중, 비어 있음, 일부만 있음, 오류, 정상. [제안]

- **STA-1** 내용의 모양을 알면 자리 표시(skeleton)를 먼저 보여 주고, 기다리는 동안 다른 일을 할 수 있게 한다. [Fluent skeleton]
- **STA-2** 끝을 알 수 있으면 진행률 막대, 모르면 도는 표시를 쓴다. 막대는 실제 진행과 맞춘다. [Fluent progressbar]
- **STA-3** 멈춰도 괜찮은 작업에는 취소를 둔다. 멈추면 잃는 것이 있으면 먼저 알린다. [Fluent progressbar]
- **STA-4** 빈 화면에는 비어 있는 이유와 다음에 할 일 하나를 둔다. [Fluent onboarding]
- **STA-5** 상태는 해당 항목 가까이에 보여 준다. [Fluent messagebar]
- **STA-6** 저절로 사라지는 알림에 중요한 내용이나 꼭 눌러야 할 버튼을 담지 않는다. [Fluent toast]
- **STA-7** 할 수 없는 명령은 왜 안 되는지, 어떻게 하면 되는지 알려 준다. [Fluent button]
- **STA-8** 눌러서 시간이 걸리면 그 자리에 진행 표시를 두고 두 번 눌리지 않게 한다. [공통]
- **STA-M1** 1초 미만은 표시하지 않고, 1~3초는 도는 표시, 3초를 넘으면 진행 막대나 안심시키는 글을 쓴다. [Fluent wait-ux]
- **STA-M2** 할 일이 없는 가벼운 토스트만 7초 뒤 사라지게 한다. 마우스를 올리면 멈추고, 네 개까지만 쌓는다. 경고와 오류는 메시지 막대로 남긴다. [Fluent toast, messagebar]
- **STA-M3** 성공은 무엇이 바뀌었는지로 말한다. `성공적으로`라는 말을 쓰지 않는다. [Fluent messagebar]

## Errors & Recovery

- **ERR-1** 오류를 알리기보다 먼저 막는다. [Learn usability]
- **ERR-2** 오류 글은 문제 바로 옆에 두고, 탓하지 않고, 고치는 방법을 말한다. `비밀번호가 너무 짧아요` 대신 `8자 이상으로 정해 주세요`. [Learn writing-style]
- **ERR-3** 오류 번호만 보여 주지 않는다. 무슨 일이 왜 생겼는지 먼저 쓴다. [Learn error-handling]
- **ERR-4** 연결이 끊기면 저장해 둔 내용과 안내를 보여 주고, 입력하던 내용은 지킨다. [Learn feedback]
- **ERR-5** 되돌릴 수 있으면 묻지 말고 실행 취소를 준다. 되돌릴 수 없는 일에만 확인을 받는다. [Learn commanding]
- **ERR-6** 확인 창은 제목에 무엇을 잃는지 쓰고, 버튼은 `삭제`와 `취소`로 한다. `예`와 `아니요`를 쓰지 않는다. [Fluent dialog]
- **ERR-7** 쓰던 내용이 있는 창을 닫으면 저장할지 묻는다. [Fluent drawer]
- **ERR-8** 실행 취소는 여러 번 되고, 바뀐 곳을 보여 준다. [공통]
- **ERR-M1** 입력 오류에는 대화상자를 쓰지 않는다. 대화상자 제목은 `오류`가 아니라 `세션이 끝났어요`처럼 구체적으로 쓴다. [Learn dialogs, error-handling]

## Forms & Input

- **FRM-1** 꼭 필요한 것만 묻고, 이미 아는 것은 알맞은 기본값으로 채워 둔다. [Learn app-settings]
- **FRM-2** 입력칸마다 늘 보이는 이름표를 위에 둔다. 칸 안의 안내 글자는 예시로만 쓴다. 입력하면 사라지기 때문이다. [Fluent field]
- **FRM-3** 직접 쓰기보다 고르기를 먼저 준다. [Learn forms]
- **FRM-4** 입력칸을 벗어날 때 바로 검사하고 그 자리에서 알린다. 쓰는 도중에는 오류를 띄우지 않는다. [Learn usability]
- **FRM-5** 입력칸 너비는 들어갈 내용의 길이에 맞춘다. [Fluent input]
- **FRM-6** 숫자, 이메일, 전화에 맞는 키보드를 띄운다. 자동 채움과 붙여넣기를 막지 않는다. [Learn forms]
- **FRM-7** 비밀번호는 가려서 받고 미리 채우지 않는다. 보이기 버튼을 둔다. [Learn forms]
- **FRM-8** 제출이 실패하면 무엇이 잘못됐는지 폼 위쪽과 해당 칸 옆에 함께 보이고, 입력한 값은 남겨 둔다. [Fluent messagebar]
- **FRM-M1** 필수 값이 찰 때까지 제출 버튼을 꺼 둘 수 있다. 꺼 두면 이유를 툴팁과 글로 알려 준다. [Learn forms; Fluent field, button]
- **FRM-M2** 필수 표시는 이름표 옆 별표로 한다. 모두 필수면 폼 앞에 한 번만 안내한다. [Fluent field]

## Accessibility

- **ACC-1** 키보드만으로 모든 일을 할 수 있게 한다. 초점은 읽는 순서로 움직이고 눈에 띄게 보인다. [Fluent accessibility]
- **ACC-2** 사용자가 움직이지 않았는데 초점을 옮기지 않는다. 창을 열 때는 창 안으로, 닫을 때는 연 자리로 보낸다. [Fluent dialog]
- **ACC-3** 아이콘 버튼과 뜻이 있는 그림에는 읽어 줄 이름을 단다. 꾸밈 그림은 건너뛰게 한다. [Fluent tablist]
- **ACC-4** 밀기, 끌기로 하는 일은 버튼으로도 할 수 있게 한다. [Learn commanding]
- **ACC-5** 누르는 요소 사이를 4px 이상, 잘못 누르면 피해가 큰 것은 더 넓게 띄운다. [Learn touch]
- **ACC-6** 소리와 영상에는 찾기 쉬운 재생·멈춤 버튼을 둔다. 저절로 재생하지 않는 것을 기본으로 한다. [공통]
- **ACC-7** 제목, 목록, 버튼은 HTML의 제 요소로 만든다. [Fluent accessibility]
- **ACC-M1** 전체 화면을 400%까지 키워도 가로로 밀지 않고 읽을 수 있게 한다. [Fluent accessibility]
- **ACC-M2** 오류와 경고는 화면 읽기가 바로 읽게, 정보와 성공은 차례를 기다려 읽게 한다. [Fluent messagebar]

## Dark Mode

- **DRK-1** 밝은 화면을 뒤집지 않고 `colors.dark` 값을 따로 쓴다. 두 화면에서 모두 대비를 확인한다. [Fluent color]
- **DRK-2** 어두운 화면에서는 위에 떠 있는 층일수록 밝게 한다. [Fluent design-tokens]
- **DRK-3** 흰 배경 그림은 어두운 화면에서 살짝 어둡게 한다. [공통]
- **DRK-M1** 화면 모드를 고르게 한다면 `밝게`, `어둡게`, `시스템 설정 사용` 세 가지를 준다. 고대비 테마도 따로 확인한다. [Learn app-settings]

## Privacy & Permissions

- **PRV-1** 기능에 필요한 것만, 그 기능을 쓰는 순간에 요청한다. 시작하자마자 묻지 않는다. [Learn location]
- **PRV-2** 무엇을 왜 쓰는지 한 문장으로 말한다. 이유가 구체적이어야 한다. [Learn location]
- **PRV-3** 거절해도 나머지 기능은 쓸 수 있게 하고, 허락하도록 꾸미거나 조르지 않는다. [Learn location; Learn best-practices]
- **PRV-4** 로그인은 되도록 늦게 요구하고, 왜 필요한지 알려 준다. [공통]
- **PRV-5** 계정 삭제를 쉽게 찾게 하고, 무엇이 지워지고 언제 끝나는지 알려 준다. [공통]
- **PRV-6** 알림의 급한 정도를 부풀리지 않는다. 광고 알림은 따로 동의를 받고 앱 안에서 끌 수 있게 한다. [Learn best-practices]

## AI Features

- **AI-1** AI가 만든 내용과 AI가 움직이는 곳을 표시한다. 사람이 쓴 것처럼 보이게 하지 않는다. [Fluent responsible-AI]
- **AI-2** 할 수 있는 일과 못하는 일을 먼저 알리고, 시작하기 쉬운 예시를 준다. [HAX 1, 2; Learn human-centered-design]
- **AI-3** 결과 옆에 고치기, 다시 만들기, 되돌리기를 둔다. 고친 것이 반영됐음을 보여 준다. [Learn human-centered-design]
- **AI-4** 삭제, 결제, 보내기처럼 되돌리기 어려운 일은 실행 전에 대상과 내용을 보여 주고 확인을 받는다. [Fluent responsible-AI; Learn approvals]
- **AI-5** AI 결과가 틀릴 수 있다고 알린다. 틀리면 피해가 큰 곳에서는 근거를 함께 보여 주고 사람이 확인하게 한다. [Fluent responsible-AI; Learn ux-guidance]
- **AI-6** 기다리는 동안 실제로 하는 일을 말한다. `처리 중` 대신 `회의록에서 할 일을 찾는 중`. [Fluent spinner]
- **AI-7** 거절하거나 실패하면 이유와 다시 해 볼 방법을 준다. [Fluent responsible-AI]
- **AI-8** 개인 정보를 쓰기 전에 허락을 받고, 무엇을 쓰고 기억하는지 밝히고, 그만둘 방법을 준다. [Fluent responsible-AI]
- **AI-9** AI를 쓰지 않거나 쓸 수 없어도 핵심 기능은 되게 한다. [HAX 8, 17]
- **AI-10** 의견 보내기는 선택으로 두고 흐름을 끊지 않는다. [HAX 15]
- **AI-M1** 모든 AI 결과에 확인하라는 안내를 붙인다. `생각한다`, `느낀다` 대신 `분석한다`, `찾는다`로 쓴다. [Fluent responsible-AI; Learn human-centered-design]
- **AI-M2** 범위를 벗어난 요청에는 경계를 말하고 할 수 있는 다음 단계를 준다. 모호하면 한 번에 하나만 묻는다. [Fluent design-interaction-behavior]
- **AI-M3** 이전 결과를 남겨 더 나았던 것으로 돌아갈 수 있게 한다. [Learn ux-guidance]

## Do's and Don'ts

**꼭 할 것**

- 촘촘한 업무 화면에는 32px 컨트롤을 쓰되, 터치 화면에서는 여백으로 44px을 채우기
- 화면마다 다섯 상태(불러오는 중, 빈 화면, 일부, 오류, 정상)를 함께 만들기
- 밝은 화면, 어두운 화면, 글자 200%, 키보드만 쓰기로 확인하기

**하지 말 것**

- 버튼을 알약 모양으로 만들기
- 밝은 화면의 `link` 값을 어두운 화면에 그대로 쓰기
- React 토스트의 기본 설정(3초, 멈춤 없음)을 그대로 쓰기
- 넓은 바탕에 반투명 효과 깔기

**만든 뒤 검사**

1. 토큰에 없는 색, 크기, 모서리를 썼는가
2. 두 화면 모드의 글자 대비가 COL-4를 넘는가
3. 누르는 영역이 CMP-2를 지키는가
4. 다섯 상태와 ERR-2, ERR-5를 지켰는가
5. 키보드와 글자 200%에서 모든 일을 할 수 있는가
6. 어긴 규칙은 번호와 이유를 적었는가
