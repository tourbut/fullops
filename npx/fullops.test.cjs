'use strict';
// npx 실행기 시험(node --test). 옛 실행기(fullops-squad.cjs)의 안전장치 가운데 실행기에 남은 것을 단언한다.
const { test, before, after } = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');
const launcher = require('./fullops.cjs');

const temps = [];
after(() => temps.forEach(dir => fs.rmSync(dir, { recursive: true, force: true })));

/** tarball 꼴의 폴더: `<루트>/npx/fullops.cjs`와 `<루트>/dist/native/fullops/`. `binary`가 바이너리 바이트다. */
function tree({ binary, sum } = {}) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'fullops-npx-'));
  temps.push(root);
  fs.mkdirSync(path.join(root, 'npx'));
  fs.copyFileSync(path.join(__dirname, 'fullops.cjs'), path.join(root, 'npx', 'fullops.cjs'));
  const log = path.join(root, 'calls.jsonl');
  // 가짜 바이너리: Windows는 이 node의 사본, 그 밖은 표식을 붙여 이 node를 띄우는 셸 스크립트다
  // (macOS의 node는 옆의 libnode를 @rpath로 불러 다른 폴더에 복사하면 뜨지 않는다).
  // 미리 읽히는 스크립트가 받은 인자를 적고 FAKE_EXIT로 끝낸다(실행기 자신의 node에서는 아무것도 안 한다)
  const preload = path.join(root, 'fake.cjs');
  fs.writeFileSync(
    preload,
    `const p = require('node:path');
if (process.env.FAKE_FULLOPS === '1' || p.basename(process.execPath).startsWith('fullops')) {
  require('node:fs').appendFileSync(${JSON.stringify(log)}, JSON.stringify([p.basename(process.argv[1]), ...process.argv.slice(2)]) + '\\n');
  process.exit(Number(process.env.FAKE_EXIT || 0));
}
`,
  );
  let bin = null;
  if (binary !== undefined) {
    const pkg = path.join(root, 'dist', 'native', 'fullops');
    const name = launcher.binaryName();
    bin = path.join(pkg, 'bin', name);
    fs.mkdirSync(path.dirname(bin), { recursive: true });
    if (binary === 'node' && process.platform === 'win32') fs.copyFileSync(process.execPath, bin);
    else if (binary === 'node')
      fs.writeFileSync(bin, `#!/bin/sh
FAKE_FULLOPS=1 exec ${JSON.stringify(process.execPath)} "$@"
`, { mode: 0o755 });
    else fs.writeFileSync(bin, binary);
    const hash = sum ?? crypto.createHash('sha256').update(fs.readFileSync(bin)).digest('hex');
    fs.writeFileSync(path.join(pkg, 'SHA256SUMS'), `${'0'.repeat(64)}  VERSION\n${hash}  bin/${name}\n`);
    fs.writeFileSync(path.join(pkg, 'VERSION'), '2.0.0\n');
  }
  const run = (args, env = {}) => {
    fs.rmSync(log, { force: true });
    const result = spawnSync(process.execPath, [path.join(root, 'npx', 'fullops.cjs'), ...args], {
      encoding: 'utf8',
      env: { ...process.env, NODE_OPTIONS: `--require "${preload.replace(/\\/g, '/')}"`, ...env },
    });
    const calls = fs.existsSync(log) ? fs.readFileSync(log, 'utf8').trim().split('\n').map(l => JSON.parse(l)) : [];
    return { status: result.status, out: result.stdout + result.stderr, calls };
  };
  return { root, bin, run };
}

let pkg;
before(() => {
  pkg = tree({ binary: 'node' });
  fs.writeFileSync(path.join(pkg.root, 'orca-catalog.json'), '{}');
});

test('인자: claude-code를 claude로 바꾸고 겹친 호스트를 합치며 모르는 것은 거절한다', () => {
  const options = launcher.parseArgs(['update', '--hosts', 'claude-code,grok,claude', '--repo', 'service repo', '--dry-run']);
  assert.equal(options.hosts, 'claude,grok');
  assert.equal(options.repo, path.resolve('service repo'));
  assert.equal(options.dryRun, true);
  assert.equal(launcher.parseArgs(['install', '--hosts', 'codex,all']).hosts, 'all');
  assert.equal(launcher.parseArgs([]).command, 'help');
  for (const bad of [
    ['install', '--hosts', 'unknown'],
    ['install', '--hosts', ','],
    ['update', '--repo'],
    ['install', '--hosts', '--dry-run'],
    ['remove'],
    ['install', '--trust'],
  ])
    assert.throws(() => launcher.parseArgs(bad), e => e instanceof launcher.Stop && e.code === 1, bad.join(' '));
  // 옛 실행기의 인자는 대신할 길을 알린다
  for (const old of [['install', '--codex-home', 'X'], ['install', '--codex-home=X']])
    assert.throws(() => launcher.parseArgs(old), e => e.code === 1 && /CODEX_HOME=/.test(e.message), old.join(' '));
});

test('OS·CPU마다 패키지 안의 바이너리 이름을 고르고 모르는 조합은 null이다', () => {
  assert.equal(launcher.binaryName('linux', 'arm64'), 'fullops-linux-arm64');
  assert.equal(launcher.binaryName('linux', 'x64'), 'fullops-linux-x64');
  assert.equal(launcher.binaryName('darwin', 'arm64'), 'fullops-darwin-arm64');
  assert.equal(launcher.binaryName('darwin', 'x64'), 'fullops-darwin-x64');
  assert.equal(launcher.binaryName('win32', 'arm64'), 'fullops.exe');
  assert.equal(launcher.binaryName('linux', 'riscv64'), null);
  assert.equal(launcher.binaryName('freebsd', 'x64'), null);
});

test('package.json의 버전이 워크스페이스 버전과 같다(릴리스 1번)', () => {
  const cargo = fs.readFileSync(path.join(__dirname, '..', 'Cargo.toml'), 'utf8');
  const version = cargo.match(/\[workspace\.package\][^[]*?version = "([^"]+)"/)[1];
  assert.equal(require('../package.json').version, version);
});

test('하위 명령을 fullops install의 인자로 바꿔 넘기고 패널 안내를 낸다', () => {
  if (process.platform !== 'win32') fs.chmodSync(pkg.bin, 0o644);
  const install = pkg.run(['install', '--hosts', 'claude-code,grok', '--dry-run']);
  assert.equal(install.status, 0, install.out);
  assert.deepEqual(install.calls, [['install', '--hosts', 'claude,grok', '--dry-run']]);
  assert.match(install.out, /orca plugin install tourbut\.fullops-panel/);
  if (process.platform !== 'win32') assert.ok(fs.statSync(pkg.bin).mode & 0o100, '실행 비트');

  assert.deepEqual(pkg.run(['update']).calls, [['install']]);
  const check = pkg.run(['check', '--hosts', 'all']);
  assert.deepEqual(check.calls, [['install', '--check', '--hosts', 'all']]);
  assert.doesNotMatch(check.out, /orca plugin/);
  // 가짜 바이너리는 node라서 --version을 받으면 기록 전에 node 버전을 찍는다. 그것이 --version이 넘어간 증거다
  for (const v of ['version', '--version', '-V']) {
    const shown = pkg.run([v]);
    assert.equal(shown.status, 0, shown.out);
    assert.ok(shown.out.includes(process.version), `${v}: ${shown.out}`);
  }
});

test('바이너리의 종료 코드를 그대로 돌려주고 실패하면 레포 단계로 가지 않는다', () => {
  for (const code of ['2', '4']) {
    const result = pkg.run(['install', '--repo', pkg.root], { FAKE_EXIT: code });
    assert.equal(result.status, Number(code));
    assert.deepEqual(result.calls, [['install']]);
  }
});

test('--repo: 활성 레포에만 셸 없이 경로를 그대로 넘기고, 켜지 않은 레포·Python판 레포·--dry-run에서는 부르지 않는다', () => {
  const repo = path.join(pkg.root, 'svc repo & $(x) `y` %PATH%');
  fs.mkdirSync(path.join(repo, '.fullops-squad'), { recursive: true });
  const fixed = path.join(os.homedir(), '.fullops', 'bin');

  // 켜지 않은 레포: upgrade는 2를 내므로 부르지 않고, 설치가 성공했으니 0과 패널 안내로 끝난다
  const inactive = pkg.run(['update', '--repo', repo], { FAKE_EXIT: '0' });
  assert.equal(inactive.status, 0, inactive.out);
  assert.deepEqual(inactive.calls, [['install']]);
  assert.match(inactive.out, /setup-fullops/);
  const exe = path.join(fixed, process.platform === 'win32' ? 'fullops.exe' : 'fullops');
  assert.ok(inactive.out.includes(`"${exe}" init --repo`), inactive.out);
  assert.match(inactive.out, /orca plugin install/);

  fs.writeFileSync(path.join(repo, '.fullops-squad', 'fullops.json'), '{}');
  const python = pkg.run(['update', '--repo', repo]);
  assert.equal(python.status, 0, python.out);
  assert.deepEqual(python.calls, [['install']]);
  assert.ok(python.out.includes(`${fixed}`), python.out);
  assert.match(python.out, /" migrate --from-python --dry-run/);

  // 옛 자리의 2.0.x 레포: upgrade가 옮기라는 안내를 낸다
  fs.writeFileSync(path.join(repo, '.fullops-squad', 'fullops.toml'), '');
  const legacy = pkg.run(['update', '--repo', repo]);
  assert.equal(legacy.status, 0, legacy.out);
  assert.deepEqual(legacy.calls, [['install'], ['upgrade', '--repo', repo]]);

  fs.rmSync(path.join(repo, '.fullops-squad'), { recursive: true });
  fs.mkdirSync(path.join(repo, '.fullops'));
  fs.writeFileSync(path.join(repo, '.fullops', 'fullops.toml'), '');
  const update = pkg.run(['update', '--repo', repo]);
  assert.equal(update.status, 0, update.out);
  assert.deepEqual(update.calls, [['install'], ['upgrade', '--repo', repo]]);

  const dry = pkg.run(['update', '--repo', repo, '--dry-run']);
  assert.deepEqual(dry.calls, [['install', '--dry-run']]);
  assert.match(dry.out, /fullops upgrade --repo/);
});

test('패널 안내는 패키지에 orca-catalog.json이 있을 때만 낸다(첫 패널 릴리스 전에는 orca가 거절한다)', () => {
  const bare = tree({ binary: 'node' });
  const result = bare.run(['install']);
  assert.equal(result.status, 0, result.out);
  assert.doesNotMatch(result.out, /orca plugin/);
});

test('sha256이 SHA256SUMS와 다르면 실행하지 않고 거절한다', () => {
  const broken = tree({ binary: 'not a binary', sum: 'a'.repeat(64) });
  const result = broken.run(['install']);
  assert.equal(result.status, 2);
  assert.deepEqual(result.calls, []);
  assert.match(result.out, /SHA256SUMS와 다릅니다/);
});

test('배포본이 없으면(릴리스 커밋 전의 main) 아무것도 실행하지 않고 만드는 길을 알린다', () => {
  const empty = tree();
  const result = empty.run(['install', '--dry-run']);
  assert.equal(result.status, 2);
  assert.deepEqual(result.calls, []);
  assert.match(result.out, /배포본\(dist\/native\/fullops\)이 없습니다/);
  assert.match(result.out, /cargo xtask dist --root/);
});

test('모르는 호스트·명령은 바이너리를 부르지 않고 종료 코드 1이다', () => {
  for (const args of [['install', '--hosts', 'cursor'], ['uninstall']]) {
    const result = pkg.run(args);
    assert.equal(result.status, 1, args.join(' '));
    assert.deepEqual(result.calls, []);
  }
  const help = pkg.run(['help']);
  assert.equal(help.status, 0);
  assert.deepEqual(help.calls, []);
  assert.match(help.out, /npx --yes github:tourbut\/fullops/);
});

test('화면 견주기: 나빠진 것과 기준에 못 미친 것을 가르고, 못 잰 값은 세지 않는다', async () => {
  const { judge, rawStyles, deviceRows, deviceOf, publicShots } = await import('../plugin/skills/fullops-frontend/measure.mjs');
  const zero = { overflow: 0, clipped: 0, contrast: 0, offtoken: 3, targets: 0, cls: 0, axe: null, misaligned: 1, offscale: null };
  assert.deepEqual(judge(zero, zero), { worse: [], left: [] });
  assert.deepEqual(judge(zero, { ...zero, offtoken: 4, contrast: 2 }), { worse: ['contrast', 'offtoken'], left: ['contrast'] });
  assert.deepEqual(judge({ ...zero, contrast: 5 }, { ...zero, contrast: 2 }), { worse: [], left: ['contrast'] });
  // 화면 밀림은 기준 안에서 움직이면 나빠진 것이 아니다. 새 쪽(전이 없음)은 기준만 본다
  assert.deepEqual(judge(zero, { ...zero, cls: 0.05 }).worse, []);
  assert.deepEqual(judge(zero, { ...zero, cls: 0.2 }), { worse: ['cls'], left: ['cls'] });
  assert.deepEqual(judge(null, { ...zero, clipped: 1 }), { worse: [], left: ['clipped'] });
  assert.deepEqual(judge(zero, { ...zero, targets: 2, contrast: 1 }, true), { worse: ['contrast'], left: ['contrast'] });

  const rows = deviceRows('| 화면 | 쓰는 기기 | 정한 이 |\n|---|---|---|\r\n| 전체 | PC와 모바일 | 사람 |\n| `/admin*` | PC 전용 | 에이전트 |\n| `/admin/scan` | 모바일 전용 | 사람 |\n| 예 | <값> | |');
  assert.deepEqual(['/', '/admin/list?q=1', '/admin/scan#top'].map(page => deviceOf(rows, page)), ['PC와 모바일', 'PC 전용', '모바일 전용']);
  assert.equal(deviceOf(rows.slice(1), '/'), undefined);

  const css = ':root { --ink: #123456; --gap: 8px }\n/* #fff */\n#fade { color: #333; background: rgb(1 2 3); margin: 0 auto; padding: var(--gap); gap: 12px }\n.a { color: var(--ink); font-size: 0.9rem }';
  assert.deepEqual(rawStyles(css), { colors: 2, raw: 2, tokens: 1 });
  // 커밋하는 기준 화면의 기록에는 이 PC의 경로, 전체 URL, 화면의 글이 없다
  const shots = { conditions: { browser: '1', theme: 'light', from: '/home/me/app', setup: '/home/me/login.mjs' }, pages: [['home', 'http://localhost/a?token=secret#me']], head: 'abc', screens: [{ page: '/a?token=secret#me', name: 'home', width: 390, theme: 'light', device: 'PC 전용', numbers: zero, examples: ['잘림: 홍길동'] }] };
  assert.deepEqual(publicShots(shots), { conditions: { browser: '1', theme: 'light' }, head: 'abc', screens: [{ page: '/a', name: 'home', width: 390, theme: 'light', device: 'PC 전용', numbers: zero }] });

  assert.deepEqual(rawStyles('<a href="#abc">글</a><path fill="#fff"/><p class="bg-[#eee]">&#123;</p>'), { colors: 2, raw: 0, tokens: 0 });
});

test('DESIGN.md: 샘플은 검사를 통과하고, 빈 틀과 망가뜨린 파일은 까닭을 낸다', async () => {
  const { checkDesign } = await import('../plugin/skills/fullops-frontend/measure.mjs');
  const samples = path.join(__dirname, '../plugin/skills/fullops-frontend/samples');
  const text = name => fs.readFileSync(path.join(samples, name, 'DESIGN.md'), 'utf8');
  const numbered = name => checkDesign(text(name)).rules.map(r => r[0]).filter(id => /-\d+$/.test(id));
  for (const [name, count] of [['apple', 108], ['google', 111], ['microsoft', 116], ['ibm', 111]]) {
    const { rules, problems } = checkDesign(text(name));
    assert.deepEqual([rules.length, problems], [count, []], name);
    assert.match(text(name), /공식 파일이 아니다/);
    assert.deepEqual(numbered(name), numbered('guide'), name);
  }
  assert.match(checkDesign(text('guide')).problems.join(), /채우지 않은 줄/);

  const good = text('ibm').replaceAll('\n', '\r\n');
  assert.deepEqual(checkDesign(good).problems, []);
  for (const [from, to, want] of [
    ['label-secondary: "#525252"', 'label-secondary: "#A8A8A8"', /label-secondary\/background 대비 2\.\d+ < 4\.5/],
    ['control-border: "#8D8D8D"', 'control-border: "#E0E0E0"', /control-border\/background 대비/],
    ['  primary: "#0F62FE"', '  primary: #0F62FE', /색 primary: 없거나/],
    ['"{colors.fill}"', '"{colors.nope}"', /없는 값 colors\.nope/],
    ['fontSize: 12px', 'fontSize: 0.6rem', /11px보다 작거나 px이 아니다/],
    ['rounded: { none: 0px, full: 9999px }', 'rounded: [0px]\r\n  - x', /읽지 못한 값의 줄/],
    ['## Dark Mode', '## Night', /절이 빠졌거나/],
    ['**COL-2**', '**COL-1**', /번호가 겹친다: COL-1/],
    ['"{spacing.md} {spacing.lg}"', '15px 16px', /button-primary: 여백 15px 16px에 spacing에 없는 값/],
    ['"{spacing.sm} {spacing.lg}"', '"{spacing.md} {spacing.lg}"', /text-field: 줄 높이와 위아래 여백의 합 44px이 height 40px보다/],
    ['**COL-2**', '**COL-b2**', /번호의 꼴이 다르다/],
    [/(\*\*COL-1\*\* .*) \[[^\]]+\]/, '$1', /근거가 없다: COL-1/],
    [/(\*\*COL-1\*\* .*) \[[^\]]+\]/, '$1 [Primer color]', /COL-1: 근거 \[Primer\]의 뜻을/],
    ['CMP-2의 영역', 'CMP-9의 영역', /없는 규칙을 가리킨다: CMP-9/],
  ]) assert.match(checkDesign(good.replace(from, to)).problems.join('\n'), want, String(from));
  // BOM은 뗀다. 참조는 값 하나나 글자 묶음을 온전한 괄호로 가리켜야 한다
  assert.deepEqual(checkDesign('\uFEFF' + good).problems, []);
  for (const [to, want] of [['"{colors.fill"', /괄호가 맞지 않는 참조/], ['"colors.fill}"', /괄호가 맞지 않는 참조/], ['"{colors}"', /없는 값 colors$/m], ['"{colors.fill.length}"', /없는 값 colors\.fill\.length/]])
    assert.match(checkDesign(good.replace('"{colors.fill}"', to)).problems.join('\n'), want, to);
  assert.match(checkDesign(good.replace('control: 48px', 'control: "{spacing.nope}"')).problems.join('\n'), /spacing\.control: 없는 값 spacing\.nope/);
  // 빠진 공통 번호는 막지 않고 알린다. 까닭을 적고 뺀 것은 알리지 않고, 다른 규칙이 가리켜도 된다
  assert.deepEqual(checkDesign(good).notes, []);
  const without = (id, line) => checkDesign(good.replace(new RegExp(`^- \\*\\*${id}\\*\\* .*$`, 'm'), line));
  assert.deepEqual(without('LAY-4', '').problems, []);
  assert.match(without('LAY-4', '').notes.join(), /없는 공통 번호: LAY-4\./);
  assert.match(without('LAY-4', '- 뺀 규칙 LAY-4:').notes.join(), /LAY-4/);
  assert.match(without('COL-4', '').problems.join(), /없는 규칙을 가리킨다: COL-4/);
  for (const id of ['LAY-4', 'COL-4']) { const { problems, notes } = without(id, `- 뺀 규칙 ${id}: 한 너비로만 쓴다 [결정 D012]`); assert.deepEqual([problems, notes], [[], []], id); }
  // LAY-5를 뺀 레포의 여백은 보지 않는다
  assert.deepEqual(checkDesign(good.replace(/^- \*\*LAY-5\*\* .*$/m, '- 뺀 규칙 LAY-5: 2px 단위로 쓴다 [결정 D012]').replace('"{spacing.md} {spacing.lg}"', '14px 16px')).problems, []);
  // 근거는 줄 끝의 대괄호다. 글 속의 대괄호는 근거로 읽지 않고, 근거를 대신하지도 못한다
  assert.deepEqual(checkDesign(good.replace('**COL-1** ', '**COL-1** [저장]을 누른다. ')).problems, []);
  assert.match(checkDesign(good.replace(/(\*\*COL-1\*\*) .*/, '$1 [공통] 버튼을 쓴다.')).problems.join(), /근거가 없다: COL-1/);
  const decided = checkDesign(good.replace(/(\*\*COL-1\*\* .*) \[[^\]]+\]/, '$1 [결정 D012]'));
  assert.deepEqual([decided.problems, decided.sources.owner], [[], 1]);
});

test('DESIGN.md: 있는 파일을 덮지 않고 시작한다', t => {
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), 'design-md-'));
  t.after(() => fs.rmSync(cwd, { recursive: true, force: true }));
  fs.mkdirSync(path.join(cwd, '.fullops'));
  const measure = (...args) => spawnSync(process.execPath, [path.join(__dirname, '../plugin/skills/fullops-frontend/measure.mjs'), ...args], { cwd, encoding: 'utf8' });
  assert.equal(measure('start', '../ibm').status, 2);
  const folder = measure('check', '.fullops');
  assert.deepEqual([folder.status, folder.stderr], [2, 'measure.mjs: .fullops: 그런 파일이 없다\n']);
  fs.writeFileSync(path.join(cwd, 'DESIGN.sources.md'), '내 것');
  assert.equal(measure('start', 'google').status, 2);
  assert.ok(!fs.existsSync(path.join(cwd, 'DESIGN.md')), '하나라도 있으면 아무것도 쓰지 않는다');
  fs.rmSync(path.join(cwd, 'DESIGN.sources.md'));
  assert.equal(measure('start', 'google').status, 0);
  const made = fs.readFileSync(path.join(cwd, 'DESIGN.md'), 'utf8');
  assert.match(made, /옆의 `DESIGN\.sources\.md`/);
  assert.equal(measure('check').status, 0);
  assert.equal(measure('start', 'guide').status, 2);
  assert.equal(fs.readFileSync(path.join(cwd, 'DESIGN.md'), 'utf8'), made);
});

test('디자인 규칙: 어긴 번호만 내고, 일부만 쟀거나 재지 못한 규칙은 모두 눈으로 볼 것이다', async () => {
  const { byRule, linkedIds } = await import('../plugin/skills/fullops-frontend/measure.mjs');
  const ids = ['COL-4', 'TYP-2', 'LAY-2', 'LAY-5', 'CMP-2', 'ACC-3', 'FRM-2', 'NAV-1', 'COL-I1'];
  const zero = { overflow: 0, clipped: 0, contrast: 0, targets: 0, touch: null, misaligned: 0, offscale: null, zoomed: null, axe: null };
  const short = ({ broken, look, hints }) => [broken.map(r => `${r.id} ${r.count}`), look, hints];
  // 모두 0이어도, 볼 대상이 없어 axe가 조용해도 지킨 것으로 내지 않는다
  for (const numbers of [zero, { ...zero, axe: 0, zoomed: 0, touch: 0 }]) assert.deepEqual(byRule(ids, [{ numbers, axe: [] }]), { broken: [], look: ids, hints: [] });
  const phone = { numbers: { ...zero, contrast: 2, touch: 1, misaligned: 1, offscale: 3, axe: 2 }, examples: ['대비: p "글" 2.0 < 4.5'], axe: [['button-name', 1, '.x'], ['html-has-lang', 1, 'html']] };
  // 모바일 전용의 PC 폭은 크게 깨진 것만 본다. offscale은 소스의 수라 화면마다 더하지 않는다
  const wide = { numbers: { ...zero, contrast: 1, targets: 4, offscale: 3, axe: 0, zoomed: 0 }, loose: true };
  const got = byRule(ids, [phone, wide]);
  assert.deepEqual(short(got), [['COL-4 3', 'CMP-2 1', 'ACC-3 1'], ['TYP-2', 'LAY-2', 'LAY-5', 'FRM-2', 'NAV-1', 'COL-I1'], ['LAY-2(1~4px 어긋난 줄 1)', 'LAY-5(var() 없이 바로 쓴 간격·글꼴 3)']]);
  assert.match(got.broken[0].why, /예: 대비: p "글"/);
  // 공통 번호를 쓰는 파일에만 잇는다. 자기 뜻으로 같은 번호를 쓰는 레포는 그대로 둔다
  const skill = path.join(__dirname, '../plugin/skills/fullops-frontend');
  assert.equal(linkedIds(fs.readFileSync(path.join(skill, 'samples/apple/DESIGN.md'), 'utf8')).length, 108);
  assert.deepEqual(linkedIds('- **COL-4** 파랑은 링크에만 쓴다.\n- **LAY-4** 칸은 넷이다.\n'), []);
  // 까닭을 적고 뺀 번호도 가진 것으로 센다. 절반 넘게 빼도 남은 규칙에는 잇는다
  const ibm = fs.readFileSync(path.join(skill, 'samples/ibm/DESIGN.md'), 'utf8');
  const keep = ['COL-4', 'LAY-4', 'CMP-2'];
  const cut = why => ibm.replace(/^- \*\*([A-Z]{2,3}-\d+)\*\* .*$/gm, (line, id) => (keep.includes(id) ? line : `- 뺀 규칙 ${id}:${why}`));
  assert.deepEqual(linkedIds(cut(' 쓰지 않는다 [결정 D012]')).filter(id => /-\d/.test(id)).sort(), [...keep].sort());
  assert.deepEqual(linkedIds(cut('')), []);
  // 작은 고침은 값과 늘 볼 묶음, 맞는 묶음만 읽는다
  assert.match(fs.readFileSync(path.join(skill, 'SKILL.md'), 'utf8'), /큰 변경\(3절\)은 정본을 다 읽고, 작은 고침은 머리 값과 COL·CMP·ACC, 맞는 묶음만 읽는다/);
});
