# 현재 작업

진행 상태와 우선순위의 정본이다. 작업 명세는 `inbox/`, 끝난 과제의 기록은 `tasks/<KEY>/`에 둔다.

| 과제 키 | 목표 | 담당 | 상태 | 지시서·원천 링크 |
|---|---|---|---|---|
| UP-DROPSIG | dropped로 닫은 RSI 신호는 닫은 뒤 새 사건만 세어 후보에서 뺀다 | dev | 완료(2.9.2 PR 대기) | jevpet RSI-7 (msg_3bdca5341c05) |
| UP-HELP | fullops 하위 명령이 -h/--help에 사용법을 exit 0으로 낸다 | dev | 버림: PR #124(명령별 --help)가 같은 일을 한다. jevpet RSI-12도 같은 건 | KnowsLink RSI-6 (msg_c66f0d9daa4a) |
| UP-STAMP | doc stamp가 처음 쓰는 front matter의 owner·summary를 추론한다 | dev | 완료(2.9.2 PR 대기) | KnowsLink RSI-7 (msg_8f02df4ac1eb) |
| UP-X01WAIT | X-01이 진행 중인 lint 실행을 기다리는 Stop을 막지 않는다 | dev | 완료(2.9.2 PR) | KnowsLink RSI-5 (msg_d2a80c3994c5) |
| UP-REVSHA | 완료 보고 여러 건인 과제에서 review need·check·waive가 최신 보고 SHA를 고르고 waive가 --sha를 받는다 | dev | 완료(2.9.3 대기) | KnowsLink RSI-8 (msg_9e9ea7ee0308) |
| UP-RSINOTE | rsi set이 --note만으로 상태를 유지한 채 메모를 갱신한다 | dev | 완료(2.9.2 PR 대기) | KnowsLink RSI-9 (msg_cae2d0db8dc9) |
| UP-REASONLESS | 사유 코드 없는 옛 CLI 사건을 cli·refuse 후보 군집에서 빼고 후보에 사유별 건수를 붙인다 | dev | 완료(2.9.3 대기) | jevpet RSI-9 (msg_97c8c9a1a2ac) |
| UP-PLANSET | plan set이 --status 플래그를 받고, 기존 행에 plan add --status만 주면 plan set을 안내한다 | dev | 완료(2.9.2 PR 대기) | KnowsLink RSI-11 (msg_0fab39a3848d) |
| UP-X03BG | 완료 알림을 받지 않은 백그라운드 하위 에이전트가 있는 worker 세션의 Stop에서 X-03을 한 번의 안내로 낮춘다 | dev | 버림: 백그라운드 대기 감지는 RSI-4 결정(미결 ask만 통과, 문구로 안내)에서 뺐다. 2.9.1 X-03 탈출구 문구가 포그라운드 대기를 안내한다 | jevpet RSI-10 (msg_e42b47ad845e) |
| UP-QAREPORT | task new가 qa/report.md를 DOC-003 통과 front matter로 미리 만든다 | dev | 완료(2.9.2 PR 대기) | KnowsLink RSI-12 (msg_174c3eae1db1) |
| UP-LINTWARN | RSI lint 후보가 실패 실행에 함께 찍힌 WARNING 코드를 실패로 세지 않는다 | dev | 완료(UP-REASONLESS와 함께, 2.9.3 대기) | KnowsLink RSI-23 (msg_9889a8d95711) |
| UP-LESSONDROP | rsi lesson이 note를 적은 dropped 항목을 근거로 받는다 | dev | 완료(2.9.2 PR) | KnowsLink RSI-33 (msg_56e5f0e00052) |
| UP-GATEBUSY | rsi gate가 기록 전인 최근 회차가 있으면 busy로 멈춘다 | dev | 완료(2.9.2 PR) | KnowsLink RSI-34 (msg_7bcbb5467749) |
| UP-BOTESC | fullops의 escalation 알림이 bot 수신자에게 거절되면 status로 다시 보낸다 | dev | 완료(2.9.3) | KnowsLink RSI-41 (msg_48f91e1e48d6) |
| UP-GATEIDLE | rsi gate가 tick의 next가 stop이면 idle로 멈춘다 | dev | 완료(2.9.4) | KnowsLink RSI-42 (msg_80b97ffcf346) |
| UP-DESIGNSTOP | 설계된 안내·멈춤(rsi gate 종료 2, merge M-04 안내)을 RSI refuse 후보에서 뺀다 | dev | 대기 | jevpet RSI-18 (msg_026683fe5372), KnowsLink RSI-44 (msg_fffda8f58769) |
| UP-UPADOPT | 업스트림 제안을 반영된 판의 근거로 adopted 닫기 | dev | 대기 선행: UP-DESIGNSTOP | jevpet RSI-19 (msg_c3523fdeb851) |
| UP-RELWORD | RSI handoff 릴리스 문구: 레포 태그·GitHub 릴리스와 자산은 배포본, 채널 게시·운영 배포는 사람 승인 | dev | 대기 선행: UP-UPADOPT | KnowsLink RSI (msg_2824fcee967f) |
| RSI-4 | 역할 규칙이 없는 체크아웃 안내에 완료 보고가 없고 RSI 회차는 rsi record로 끝낸다고 적는다 | dev | 대기 선행: UP-RELWORD | RSI 레저 RSI-4 (msg_c2cd6a112b68) |
| UP-PRECHECK | 완료 보고 전 rsi check가 갈림점..HEAD를 검사하고, 못 하면 usage가 아닌 전용 사유로 멈춘다 | dev | 대기 선행: RSI-4 | jevpet RSI-31 (msg_35e3379698d1) |
| UP-T18READ | T-18이 RSI 기록 폴더의 읽기(읽기 cmdlet, cd 뒤 읽기)를 막지 않고 쓰기만 막는다 | dev | 대기 선행: UP-PRECHECK | jevpet RSI-32 (msg_fe2c03b8ff25) |
| UP-DONEINBOX | 인박스 완료 안내를 '완료 보고를 채워 커밋한 뒤 fullops done'으로 고친다 | dev | 대기 선행: UP-T18READ | jevpet RSI-33 (msg_10a83c5ed151) |
| UP-TICKBUSY | 다른 세션이 연 기록 전 회차가 있으면 rsi tick이 busy로 멈춘다(회차 줄에 세션을 적는다) | dev | 대기 선행: UP-DONEINBOX | jevpet RSI-38 (msg_43179dff83a0) |
| UP-T18SED | T-18이 sed -n 같은 읽기와 기록 폴더 밖으로 가는 방향 바꾸기를 쓰기로 보지 않는다 | dev | 대기 선행: UP-TICKBUSY | jevpet RSI-39 (msg_43179dff83a0) |
| UP-USAGESHAPE | 사용량 기록에 플래그 이름을 남기고 인자 없는 호출을 usage_bare로 갈라 RSI 후보에서 빼며 plan set이 --role을 받는다 | dev | 대기 선행: UP-T18SED | jevpet RSI-44 (msg_12590cbe766f) |
| UP-DIRECTLAND | dev 직접 작업의 RSI 과제는 완료 SHA가 원격 기본 브랜치에 들어가면 병합된 것으로 본다 | dev | 대기 선행: UP-USAGESHAPE | 쿠어 (msg_5368a0390adc) |
| UP-SKILLSKIP | npx 설치에서 이미 깔린 스킬 묶음은 다시 부르지 않고 스킬 설치 한 번의 제한을 180초로 줄인다 | dev | 대기 선행: UP-DIRECTLAND | 쿠어 (msg_fe77a663edf1) |
| UP-TICKTHEN | rsi tick이 판정 뒤 같은 회차의 다음 단계(then)를 알리고 스킬이 tick을 다시 부르지 않게 한다 | dev | 대기 선행: UP-SKILLSKIP | KnowsLink RSI-50 (msg_b1496e4bb6b9) |
| UP-SELFARG | 첫 인자가 실행 파일 자신의 경로면 건너뛰어 '모르는 명령'으로 끝나지 않게 한다 | dev | 대기 선행: UP-TICKTHEN | 쿠어 (msg_d4533d00d91a) |
| UP-OLDTRIM | 실행본을 교체할 때 옛 실행본은 최근 2개만 남기고 지운다(잠긴 것은 다음에) | dev | 대기 선행: UP-SELFARG | 쿠어 (msg_75b36d0ab50e) |
| RSI-11 | 배정 뒤 첫 턴을 시작하지 못한 worker(시작 화면 멈춤)를 wait가 알린다 | dev | 대기 선행: UP-OLDTRIM | RSI 레저 RSI-11 (msg_40085e5e3d3b) |
| RSI-16 | fullops 로컬 MCP 서버(혼합형)의 설계 문서를 쓴다(구현 없음) | dev | 대기 선행: RSI-11 | RSI 레저 RSI-16 (msg_b30bc62b7183) |
| RSI-51J | rsi check 면제를 같은 과제의 수정 SHA가 위반 경로에서 같으면 이어 받는다 | dev | 완료(2.9.11) | jevpet RSI-51 (msg_67ffd961c825) |
| RSI-20 | 완료 보고가 온 과제가 status·handover에 계속 '재배정 대기'로 보이지 않게 한다 | dev | 대기 선행: RSI-51J | RSI 레저 RSI-20 (msg_f4e36482780b) |
| UP-ADDONLY | rsi check가 기존 시험 파일에 새 최상위 시험만 더한 것을 기존 시험 변경으로 잡지 않는다 | dev | 대기 선행: RSI-16 | 쿠어 D011 답(msg_689e0a845f00) |
| UP-SUBGLUE | T-18이 $(…)에 붙은 RSI 기록 경로를 명령으로 잘못 읽어 읽기 명령을 막지 않게 한다 | dev | 대기 선행: RSI-20 | KnowsLink RSI-52 (msg_3aea7685020f) |
| UP-SELFARG2 | 첫 인자가 어느 자리의 fullops 실행 파일 경로든 건너뛴다(2.9.9 재현) | dev | 대기 선행: UP-SUBGLUE | 쿠어 (msg_27f1634d5fb3) |
| UP-REBASELAND | dev 직접 작업의 완료 기록 SHA가 push 전 rebase로 바뀌어도 병합된 것으로 본다(같은 패치를 원격 기본 브랜치에서 찾는다) | dev | 완료(2.9.12) | lead 관찰: 2.9.10 뒤 RSI-11·16·20 unregistered |
| UP-PURPOSELOG | PLANS 배정 기록 줄에 배정 목적을 적고, 재배정 수는 --reason이 붙은 배정만 센다 | dev | 완료(2.9.12) | jevpet RSI-57 (msg_d812110c5f2f) |
| RSI-24 | lint가 실패한 실행의 로그를 last-fail/에 남겨 다음 실행이 덮지 않게 한다 | dev | 완료(2.9.13) | RSI 레저 RSI-24 (msg_77ddb0858816) |
| RSI-23 | T-18이 이름이 rsi인 워크트리 경로를 RSI 기록 폴더로 오인하지 않게 한다 | dev | 버림: 2.7.3에서 이미 고쳐짐, 낡은 플러그인 hook | RSI 레저 RSI-23 (msg_6a2d8e0df153) |
| RSI-25 | dev 직접 작업에서 커밋을 보탠 뒤 fullops done이 완료 SHA를 새 HEAD로 옮긴다 | dev | 완료(2.9.13) | RSI 레저 RSI-25 (msg_54eb314dfbbd) |
| RSI-27 | 플러그인 캐시에 더 새 판이 있으면 UserPromptSubmit에서 세션당 한 번 다시 열라고 알린다 | dev | 완료(2.9.13) | RSI 레저 RSI-27 (msg_482e21b54e89) |
| UP-QASTATUS | fullops done이 qa/report.md front matter status를 review로 맞추거나 허용값이 아니면 안내한다 | dev | 완료(2.9.13) | KnowsLink RSI-65 (msg_4d794c35a754) |
| RSI-21 | rsi check(직접 작업)가 범위에 끼어든 다른 과제의 커밋을 이 과제 변경으로 세지 않는다 | dev | 대기 | RSI 레저 RSI-21 (msg_bff931962fff) |
| RSI-29 | wait의 시작하지 못한 worker 알림에 터미널 화면 끝 줄과 원인(limit·credit)을 붙인다 | dev | 대기 선행: RSI-21 | RSI 레저 RSI-29 (msg_90fcf54a92bf) |
| UP-STARSKIP | 이름을 모르는 스킬 묶음(*)은 의존 목록 지문이 같고 지난 설치가 그 호스트들에서 끝났으면 다시 받지 않는다 | dev | 완료(2.9.15) | 쿠어 msg_f53a99dc340e(2.9.13 설치 4분, skills 재설치) |
| UP-STARTPROBE | 실행본을 바꿔 넣은 직후 새 실행본이 --version에 시간 안에 답하지 못하면 앞 실행본으로 되돌린다 | dev | 완료(2.9.15) | KnowsLink KL-UP-1210-A·B (msg_a9375b78f769) |
| UP-X03LINT | fullops-work 스킬의 lint·CI 대기 안내를 포그라운드 한 가지로 바로잡는다(Claude Code는 Bash timeout 600000) | dev | 완료(2.9.16) | KnowsLink RSI-76 (msg_3e9526c456f6) |
| UP-X06WAIT | X-06이 독립 리뷰 배정이 돌거나 결정이 열린 과제의 완료 보고는 대기로 보고 막지 않는다 | dev | 완료(2.9.16) | KnowsLink RSI-77 (msg_6dfdd2259211) |
| RSI-32 | cargo xtask bump <판>이 판 올림이 고칠 여섯 곳을 맞추고 노트 뼈대를 만든다 | dev | 완료(2.9.17) | RSI 레저 RSI-32 |
| RSI-31 | cargo xtask verify-release <태그>가 태그 배포본의 VERSION·SHA256SUMS를 한 번에 확인한다 | dev | 완료(2.9.17) | RSI 레저 RSI-31 |
| RSI-33 | fullops rsi observe <ID>가 닫힌 것을 포함해 그 과제와 사건 줄을 한 화면에 보인다 | dev | 완료(2.9.17) | RSI 레저 RSI-33 |
| UP-SUPERSEDE | rsi set --supersede가 닫힌 판정을 원 사건을 보존한 채 사유·근거와 함께 정정한다 | dev | 완료(2.9.18) | KnowsLink RSI-80 (msg_e3875490a141) |
| UP-X05GRACE | 리뷰 배정 직후 lead Stop이 X-05·X-06으로 막히는 원인을 확인하고(worker-show 답·세션 깨움), 필요하면 막 띄운 배정을 살아 있는 것으로 본다 | dev | 보류(jevpet 다음 발생의 차단 문구·worker-show 답 대기) | jevpet RSI-83 (msg_67fa2f033163) |
| UP-REFUSESUB | 거절·usage 오류 사건에 사유 하위 갈래와 위치 인자 개수를 남기고 rsi tick 후보에 하위 갈래별 건수를 보인다 | dev | 완료(2.9.18) | jevpet RSI-84 (msg_489628f0d548) |
| UP-LOSTDONE | hook 실패·시간 초과로 fullops 기록 없이 읽음 처리된 worker_done을 wait·merge가 Orca에서 되찾아 통합 대기로 적고, M-02 문구가 그 복구를 알린다 | dev | 완료(2.9.18) | jevpet RSI-86 (msg_5629bd118702) |
| RSI-34 | rsi check의 위반 종료에 사유 violation을 적고 설계된 멈춤으로 보아 refuse:rsi:other 후보에서 뺀다 | dev | 완료(2.9.18) | RSI 레저 RSI-34 |
| UP-RV00FLAKE | Windows CI에서 review snapshot --sha가 간헐적으로 RV-00(구현자 세션 모름)으로 거절되는 원인을 찾아 고친다(review_reject_reopens_and_the_fix_round_merges) | dev | 보류(재현 안 됨: 다음 Windows CI 발생의 state.json·세션 파일을 받아 원인 확인) | 쿠어 msg_13180d75af28 4번 |
| RSI-36 | [rsi] release 문구를 cargo xtask bump·verify-release 두 명령으로 바꾼다 | dev | 완료(2.9.18) | RSI 레저 RSI-36 |
| UP-FASTREL | 병합에서 태그까지 5분 안: PR에서 시험한 트리를 병합한 릴리스는 시험 행렬을 건너뛰고, release의 check와 build를 나란히 돌린다 | dev | 완료(2.9.18) | 쿠어 msg_13180d75af28(주인 승인 msg_8f0b28126be4) |
| UP-HOLDCLOSE | 병합하지 않을 보류 보고를 completion close로 닫고, status가 오래된 보류에 일수를 붙인다 | dev | 완료(2.9.19) | KnowsLink RSI-82 (msg_4a7f248ef193) |
| UP-RSILEVEL | [rsi] level 1·2·3이 rsi tick·dream 지침, rsi add 갈래, 하루 과제 상한 기본값을 정한다(기본 2=지금 동작) | dev | 완료(2.9.19) | 쿠어 msg_a7507fcb1ec4(주인 지시) |
| UP-REVTESTS | 리뷰 판정에서 줄을 더하기만 한 시험 파일(새 시험)을 코드 줄로 세지 않는다(삭제 줄이 있는 시험 변경은 센다) | dev | 완료(2.9.20) | 쿠어 msg_6fababc798a8(주인 위임) |
| UP-NEXTEST | Windows CI 시험을 cargo-nextest로 돌리고 cargo test와 시험 수가 같은지 확인한다 | dev | 완료(2.9.20) | 쿠어 msg_6fababc798a8(주인 위임) |
| UP-LESSONLEN | rsi lesson 200자 상한을 사용법·스킬에 적고 초과 거절을 usage 기록의 case too_long으로 남긴다 | dev | 완료(2.9.20) | KnowsLink RSI-93 (msg_189983f3f201) |
| UP-LINTREUSE | merge가 병합 트리와 worker 통과 트리의 차이가 .fullops 기록 파일뿐이면 worker lint를 재사용한다 | dev | 완료(2.9.20) | 쿠어 msg_29635b8a3bf7(KnowsLink SAR-FASTSHIP) |
| RSI-40 | rsi 판정의 '뒤' 창과 판정 대기를 릴리스 기록 시각부터 센다(없으면 병합 시각) | dev | 완료(2.9.21) | RSI 레저 RSI-40 |
| RSI-41 | 낡은 실행본 넘김 알림을 세션 핸들·설치 판마다 한 번만 낸다(넘김은 그대로) | dev | 완료(2.9.21) | RSI 레저 RSI-41 |
| RSI-42 | status 글 출력에서 PLANS 완료이고 마지막 보고가 성공한 직접 작업인 과제를 건수 한 줄로 접는다 | dev | 완료(2.9.21) | RSI 레저 RSI-42 |
| RSI-43 | 지표의 완료 과제 수에 성공한 직접 작업 보고를 보고 시각 기준으로 넣는다 | dev | 완료(2.9.21) | RSI 레저 RSI-43 |
| RSI-44 | lint ANTI-004가 시험 API의 skip·only·todo와 앞에 단어·점이 없는 pending(만 잡게 좁힌다 | dev | 완료(2.9.21) | RSI 레저 RSI-44 |
| UP-WINSPLIT | Windows CI 시험을 nextest 몫 두 개로 나눠 두 러너에서 돌리고 건수로 시험 집합을 확인한다 | dev | 완료(2.9.21) | 쿠어 msg_27c81c54e8ce(주인 위임) |
| UP-LINTPATHS | lint: paths가 맞은 시험 명령은 코드 확장자 밖 파일만 바뀌어도 돌고, lint.md가 코드 확장자 밖 파일을 시험하는 법을 적는다 | dev | 완료(2.9.22) | KnowsLink RSI-96 (msg_8b413347856a) |
| UP-UNMERGEDLAND | rsi tick·observe가 보류·닫힌 보고와 기본 브랜치에 없는 SHA의 보고를 병합(landed)으로 보지 않는다 | dev | 완료(2.9.23) | KnowsLink RSI-100 (msg_9991ca4d2f27) |
| RSI-45 | wait가 생존 확인으로 끝난 worker의 과제 키·역할과 다시 배정할 명령을 글 출력과 next에 낸다 | dev | 완료(2.9.23) | RSI 레저 RSI-45 |
| UP-T18PSUB | T-18이 PowerShell 괄호 하위 식으로 계산한 RSI 기록 경로의 읽기를 막지 않는다(쓰기는 계속 막는다) | dev | 완료(2.9.23) | KnowsLink RSI-101 (msg_db940d74a42a) |

행은 표 구분선 바로 아래부터 이어 적는다. 착수 전 상태 칸은 아래 셋 중 하나로 시작한다.
- `대기`: 선행 과제가 모두 report 노드 이상이면 배정한다. 선행 과제는 같은 칸에 `선행: <과제 키>, <과제 키>`로 적는다.
- `대기(사람: <무엇>)`: 사람을 기다린다(배포, 운영, 결정 D<번호>, 시안 검토 등). 자동 배정하지 않고 뒤 행을 막지 않는다.
- `보류(<사유>)`: 일부러 멈춘 행이다.
지시서·원천 링크 칸이 빈 행은 위임된 일이 아니다. 사용자 지시와 날짜나 승인된 의도를 적는다.

## 위임 범위

사용자가 묻지 않고 이어 가도 된다고 한 범위를 사용자 원문·날짜·끝 조건으로 적는다. 배포와 운영 작업(부하 테스트·backfill·데이터 정리)은 위임하지 않는다.
