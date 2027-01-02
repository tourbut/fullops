#!/usr/bin/env node
// 화면을 같은 조건으로 찍고, 결함을 세고, 전후를 견준다. `DESIGN.md`를 만들고(start) 검사한다(check). 레포에 이미 있는 Playwright와 axe-core만 쓴다.
// 도구가 없으면 숫자를 만들지 않고 `못 잼` 줄을 낸 뒤 0으로 끝난다. 쓰는 법은 compare.md와 design-md.md에 있다.
import { execFileSync } from 'node:child_process'
import { randomInt } from 'node:crypto'
import { appendFileSync, copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from 'node:fs'
import { createRequire } from 'node:module'
import { basename, dirname, join, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { parseArgs } from 'node:util'

const HEIGHT = { 390: 844, 1280: 800, 1920: 1080 }
// 쓰는 기기마다 재는 폭과 눈으로 볼 것. 1280은 흔한 PC 화면 가운데 가장 좁고 1920은 가장 흔하다
const DEVICES = {
  'PC 전용': [[1280, 1920], '넓은 폭의 활용, 표와 많은 정보, 마우스와 키보드로 쓰기. 휴대폰 배치는 만들지 않는다'],
  'PC와 모바일': [[390, 1280], '두 폭에서 같은 일을 끝까지 할 수 있는가'],
  '모바일 전용': [[390, 1280], '한 손으로 닿는 자리의 주된 단추, 누르는 크기, 화면 키보드에 가리는 입력칸'],
}
const KEYBOARD = 336 // shortcut: 휴대폰 화면 키보드의 높이를 하나로 어림한다. 기기마다 다르면 실제 기기에서 본다
const LOOSE = ['overflow', 'clipped', 'contrast', 'axe', 'zoomed'] // 모바일 전용 화면은 PC 폭에서 이것만 본다
const SHOT_HEIGHT = 1600 // shortcut: 위에서 이만큼만 찍는다(숫자는 쪽 전체). 아래쪽이 바뀌었으면 URL에 `#앵커`를 붙인다
const MAX_FIXES = 2
const REF = '.fullops/docs/design-docs/reference'
const OWNER_PICKS = '.fullops/docs/evaluations/blind.jsonl'

// [이름, 보일 글, 통과 기준]. 기준이 null이면 전보다 나빠지지 않으면 된다. 앞 네 이름과 뜻은 기록 형식(v1)의 계약이다
export const METRICS = [
  ['overflow', '화면 오른쪽으로 넘친 요소', 0],
  ['clipped', '잘린 글', 0],
  ['contrast', '글자 대비 미달', 0],
  ['offtoken', 'var() 없이 바로 쓴 색', null],
  ['targets', '작고 붙어 있는 누르는 영역', 0],
  ['cls', '화면 밀림(CLS)', 0.1],
  ['axe', '접근성 위반(axe)', 0],
  ['zoomed', '200%로 확대하면 잘리는 글', 0],
  ['covered', '화면 키보드에 가린 입력칸', 0],
  ['touch', '44px보다 작은 누르는 영역', null],
  ['misaligned', '1~4px 어긋난 줄', null],
  ['offscale', 'var() 없이 바로 쓴 간격·글꼴', null],
]
// 결함의 수를 `DESIGN.md`의 규칙 번호에 잇는다: 번호 → [센 것, axe 규칙]. 샘플과 틀이 함께 쓰는 공통 번호다.
// 모두 규칙의 일부만 재므로 어긴 것만 말할 수 있다. 0이어도 지킨 것이 아니다
const LINKS = {
  'COL-4': [['contrast'], []],
  'TYP-2': [['zoomed'], ['meta-viewport']],
  'TYP-4': [['clipped'], []],
  'LAY-4': [['overflow'], []],
  'CMP-2': [['targets', 'touch'], []],
  'FRM-2': [[], ['label', 'select-name']],
  'FRM-6': [[], ['autocomplete-valid']],
  'ACC-1': [[], ['scrollable-region-focusable']],
  'ACC-3': [[], ['button-name', 'link-name', 'input-button-name', 'summary-name', 'aria-command-name', 'aria-toggle-field-name', 'image-alt', 'input-image-alt', 'svg-img-alt', 'role-img-alt', 'area-alt', 'object-alt']],
  'ACC-6': [[], ['no-autoplay-audio']],
  'ACC-7': [[], ['list', 'listitem', 'definition-list', 'dlitem']],
}
// 어겼다고 단정하지 못하지만 먼저 볼 곳을 알려 주는 것
const HINTS = { 'LAY-2': 'misaligned', 'LAY-5': 'offscale' }
const PLACES = { contrast: '대비: ', zoomed: '200% 확대 ', clipped: '잘림: ', overflow: '넘침: ', targets: '누르는 영역: ', touch: '44px 미만: ', misaligned: '줄 맞춤: ' }
const INFO = [['sizes', '글자 크기 가짓수'], ['colors', '색 가짓수'], ['fonts', '글꼴 가짓수']]

/** 한 화면의 전후를 견준다. 잴 수 없던 값(null)은 어느 쪽으로도 세지 않는다. `loose`면 크게 깨진 것만 본다. */
export function judge(before, after, loose) {
  const known = v => typeof v === 'number'
  const metrics = METRICS.filter(([k]) => !loose || LOOSE.includes(k))
  const worse = metrics.filter(([k, , limit]) =>
    before && known(before[k]) && known(after[k]) && after[k] > Math.max(before[k], k === 'cls' ? limit : 0))
  const left = metrics.filter(([k, , limit]) => limit !== null && known(after[k]) && after[k] > limit)
  return { worse: worse.map(m => m[0]), left: left.map(m => m[0]) }
}

/** `쓰는 기기` 표의 줄(`| 화면 | 쓰는 기기 | … |`). 화면은 `전체`나 URL 경로(끝의 `*`는 그 아래 전부)다. */
export function deviceRows(text) {
  return text.split('\n').map(line => line.trim().replace(/^\||\|$/g, '').split('|').map(cell => cell.trim().replace(/`/g, '')))
    .filter(cells => cells.length > 1 && cells[1] in DEVICES).map(([screen, device]) => [screen, device])
}

/** 화면 하나의 값: 그 화면을 가리키는 가장 긴 줄, 없으면 `전체`. */
export function deviceOf(rows, page) {
  const path = page.split(/[?#]/)[0]
  const own = rows.filter(([screen]) => (screen.endsWith('*') ? path.startsWith(screen.slice(0, -1)) : path === screen))
  return (own.sort((a, b) => b[0].length - a[0].length)[0] ?? rows.find(([screen]) => screen === '전체'))?.[1]
}

/** 화면 파일의 글에서 var()를 거치지 않고 쓴 색과 간격·글꼴을 센다. 토큰을 정하는 줄(`--이름: 값`)은 뺀다. */
export function rawStyles(text) {
  const source = text.replace(/\/\*[\s\S]*?\*\/|<!--[\s\S]*?-->/g, '').replace(/--[\w-]+\s*:[^;}]*/g, '')
  // shortcut: `white` 같은 색 이름은 세지 않는다. 본문의 낱말과 가릴 수 없다
  const colors = source.match(/(?<=[:(,[='"\s])(?<!(?:href|id|for)=["']|url\(["']?)#(?:[\da-f]{8}|[\da-f]{6}|[\da-f]{3,4})\b(?!\s*[{\w-])|\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch)\(\s*[\d.]|\bcolor\(\s*[a-z]/gi)
  let raw = 0, tokens = 0
  for (const [, value] of source.matchAll(/(?<![\w-])(?:margin|padding|gap|row-gap|column-gap|font-size|font-family)(?:-(?:top|right|bottom|left|inline|block)(?:-(?:start|end))?)?\s*:\s*([^;}\n]+)/g)) {
    if (value.includes('var(')) tokens++
    else if (/[1-9][\d.]*(?:px|r?em)\b|\.\d+r?em\b|,/.test(value)) raw++
  }
  return { colors: colors?.length ?? 0, raw, tokens }
}

/** `DESIGN.md`의 번호 붙은 규칙: `- **COL-1** 글 [근거]` 줄의 [번호, 글]. */
export const designRules = text => [...text.matchAll(/^- \*\*([A-Z]{2,3}-[A-Z]?\d+)\*\* (.+)$/gm)].map(([, id, rule]) => [id, rule])
/** 까닭을 적고 뺀 번호: `- 뺀 규칙 LAY-4: <까닭>` 줄. */
const droppedIds = text => [...text.matchAll(/^- 뺀 규칙 ([A-Z]{2,3}-[A-Z]?\d+): \S/gm)].map(m => m[1])

const isFile = path => statSync(path, { throwIfNoEntry: false })?.isFile() ?? false
const sampleOf = name => join(dirname(fileURLToPath(import.meta.url)), 'samples', name)
/** 빈 틀에 있는 공통 번호. */
const commonIds = () => { const file = join(sampleOf('guide'), 'DESIGN.md'); return isFile(file) ? designRules(readFileSync(file, 'utf8')).map(r => r[0]) : [] }
/** 잰 결과를 이을 번호들. 공통 번호를 절반 넘게 가진(까닭을 적고 뺀 것도 센다) 파일만이다: 자기 뜻으로 `COL-4`를 쓰는 레포에 잇지 않는다. */
export function linkedIds(text) {
  const ids = designRules(text).map(r => r[0]), common = commonIds(), known = [...ids, ...droppedIds(text)]
  return common.filter(id => known.includes(id)).length > common.length / 2 ? ids : []
}

/** 잰 결과로 어긴 규칙을 가린다. 나머지는 0이든 재지 못했든 `look`(눈으로 볼 것)이다. */
export function byRule(ids, screens) {
  const label = k => METRICS.find(m => m[0] === k)[1]
  const sum = k => {
    const seen = screens.filter(s => !s.loose || LOOSE.includes(k)).map(s => s.numbers[k]).filter(v => typeof v === 'number')
    if (!seen.length) return null
    return k === 'offscale' ? seen[0] : seen.reduce((a, b) => a + b) // offscale은 소스에서 세어 화면마다 같은 값이다
  }
  const place = k => screens.flatMap(s => s.examples ?? []).find(line => PLACES[k] && line.startsWith(PLACES[k]))
  const broken = [], look = [], hints = []
  for (const id of ids) {
    const [metrics, axe] = LINKS[id] ?? [[], []]
    const counted = metrics.map(k => [label(k), sum(k), place(k)])
    const found = screens.flatMap(s => s.axe ?? []).filter(([rule]) => axe.includes(rule))
    counted.push(['접근성 위반(axe)', found.reduce((a, [, n]) => a + n, 0), found[0] && `${found[0][0]}: ${found[0][2]}`])
    const bad = counted.filter(c => c[1] > 0)
    if (bad.length) broken.push({ id, count: bad.reduce((a, c) => a + c[1], 0), why: bad.map(([what, n, at]) => `${what} ${n}${at ? `, 예: ${at}` : ''}`).join('; ') })
    else look.push(id)
    if (sum(HINTS[id]) > 0) hints.push(`${id}(${[`${label(HINTS[id])} ${sum(HINTS[id])}`, place(HINTS[id])].filter(Boolean).join(', ')})`)
  }
  return { broken, look, hints }
}

// 아래는 `DESIGN.md` 파일 자체의 검사다. 화면은 보지 않는다
const SECTIONS = ['Overview', 'Colors', 'Typography', 'Layout', 'Elevation & Depth', 'Shapes', 'Motion & Micro-interaction', 'Voice & Content Strategy', 'Components', 'Navigation & Structure', 'States & Feedback', 'Errors & Recovery', 'Forms & Input', 'Accessibility', 'Dark Mode', 'Privacy & Permissions', 'AI Features', "Do's and Don'ts"]
const BACKS = ['background', 'background-grouped', 'surface']
const INKS = ['label', 'label-secondary', 'link', 'error', 'success', 'warning']
const PAIRS = [...INKS.flatMap(ink => BACKS.map(back => [ink, back])), ['on-primary', 'primary'], ['on-primary', 'primary-pressed'], ['on-error', 'error'], ['on-fill', 'fill']]

/** 머리의 YAML 가운데 `DESIGN.md`가 쓰는 꼴만 읽는다: 들여쓴 `이름: 값`과 한 줄 `{ 이름: 값, … }`. 다른 꼴은 오류다. */
function readTokens(head) {
  const plain = v => /^(["'])(.*?)\1/.exec(v)?.[2] ?? v.replace(/(^|\s+)#.*$/, '').trim()
  const root = {}, stack = [[-1, root]]
  for (const line of head.split('\n')) {
    if (/^\s*(#|$)/.test(line)) continue
    const [, indent, key, value] = /^( *)([\w-]+):\s*(.*?)\s*$/.exec(line) ?? []
    if (!key) throw new Error(`읽지 못한 값의 줄: ${line.trim()}`)
    while (stack.at(-1)[0] >= indent.length) stack.pop()
    const into = stack.at(-1)[1]
    if (value.startsWith('{')) {
      const pairs = [...value.slice(1).matchAll(/([\w-]+):\s*("[^"]*"|'[^']*'|[^,{}]+)\s*[,}]/g)]
      if (pairs.map(m => m[0]).join('').replace(/\s/g, '') !== value.slice(1).replace(/\s+#.*$/, '').replace(/\s/g, '')) throw new Error(`읽지 못한 값의 줄: ${line.trim()}`)
      into[key] = Object.fromEntries(pairs.map(m => [m[1], plain(m[2])]))
    } else if (value) into[key] = plain(value)
    else stack.push([indent.length, into[key] = {}])
  }
  return root
}

/** `DESIGN.md`의 절, 값, 대비, 규칙 번호와 근거를 본다. */
export function checkDesign(source) {
  const text = source.replace(/^\uFEFF/, '').replace(/\r\n/g, '\n'), problems = [], notes = []
  const [, head, body] = /^---\n([\s\S]*?)\n---\n([\s\S]*)$/.exec(text) ?? []
  if (!head) return { rules: [], problems: ['맨 앞에 `---`로 감싼 값이 없다'] }
  const rules = designRules(body), ids = rules.map(r => r[0])
  const blank = text.split('\n').flatMap((line, i) => (line.includes('<채울 것') ? [i + 1] : []))
  if (blank.length) return { rules, problems: [`채우지 않은 줄 ${blank.length}개: ${blank.slice(0, 30).join(', ')}`] }
  let tokens
  try { tokens = readTokens(head) } catch (error) { return { rules, problems: [error.message] } }

  const heads = [...body.matchAll(/^## (.+)$/gm)].map(m => m[1]).filter(h => SECTIONS.includes(h))
  if (heads.join('|') !== SECTIONS.join('|')) problems.push(`절이 빠졌거나 차례가 다르다. 차례: ${SECTIONS.join(', ')}`)

  const { colors = {}, typography = {}, spacing = {}, components = {} } = tokens
  // 가리킨 것은 값 하나이거나 글자 묶음(`{typography.body}`)이다. 묶음 전체나 값 속의 값은 아니다
  const at = ref => ref.split('.').reduce((o, k) => (typeof o === 'object' && Object.hasOwn(o, k) ? o[k] : undefined), tokens)
  const points = ref => { const to = at(ref); return typeof to === 'string' || (typeof to === 'object' && /^typography\.[^.]+$/.test(ref)) }
  const refs = (where, value) => {
    if (typeof value === 'object') return Object.entries(value).forEach(([k, v]) => refs(`${where}.${k}`, v))
    for (const [, ref] of value.matchAll(/\{([^{}]*)\}/g)) if (!points(ref)) problems.push(`${where}: 없는 값 ${ref}`)
    if (/[{}]/.test(value.replace(/\{[^{}]*\}/g, ''))) problems.push(`${where}: 괄호가 맞지 않는 참조 ${value}`)
  }
  for (const name of ['colors', 'typography', 'spacing', 'rounded', 'motion', 'components']) refs(name, tokens[name] ?? {})
  const px = v => (/^[\d.]+px$/.test(v ?? '') ? parseFloat(v) : NaN)
  const flat = v => (v ?? '').replace(/\{([^{}]*)\}/g, (_, ref) => at(ref))
  const pairs = [...PAIRS]
  for (const [name, part] of Object.entries(components)) {
    const [ink, back] = [part.textColor, part.backgroundColor].map(v => /^\{colors\.([\w-]+)\}$/.exec(v)?.[1])
    if (ink && back) pairs.push([ink, back])
    const pads = flat(part.padding).split(/\s+/).filter(Boolean)
    if (ids.includes('LAY-5') && pads.some(v => !/^0(px)?$/.test(v) && !Object.values(spacing).includes(v))) problems.push(`${name}: 여백 ${pads.join(' ')}에 spacing에 없는 값이 있다(LAY-5)`)
    const need = px(at(/typography\.[\w-]+/.exec(part.typography)?.[0] ?? '')?.lineHeight) + px(pads[0]) + px(pads[2] ?? pads[0])
    if (need > px(flat(part.height))) problems.push(`${name}: 줄 높이와 위아래 여백의 합 ${need}px이 height ${flat(part.height)}보다 크다`)
  }
  const light = v => { const [r, g, b] = [1, 3, 5].map(i => parseInt(v.slice(i, i + 2), 16) / 255).map(c => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b }
  const low = []
  const { dark = {}, ...day } = colors
  for (const [mode, set] of [['밝은 화면', day], ['어두운 화면', dark]]) {
    for (const name of new Set([...pairs.flat(), 'control-border', ...Object.keys(day), ...Object.keys(dark)])) if (!/^#[\da-f]{6}$/i.test(set[name] ?? '')) problems.push(`${mode}: 색 ${name}: 없거나 #RRGGBB가 아니다`)
    const seen = new Set()
    for (const [ink, back, need] of [...pairs.map(p => [...p, 4.5]), ...BACKS.map(back => ['control-border', back, 3])]) {
      if (seen.has(`${ink}/${back}`) || ![ink, back].every(k => /^#[\da-f]{6}$/i.test(set[k] ?? ''))) continue
      seen.add(`${ink}/${back}`)
      const [a, b] = [light(set[ink]), light(set[back])], ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)
      if (need === 4.5) low.push(ratio)
      if (ratio < need) problems.push(`${mode}: ${ink}/${back} 대비 ${ratio.toFixed(2)} < ${need}`)
    }
  }
  if (!Object.keys(typography).length) problems.push('typography가 없다')
  for (const [name, type] of Object.entries(typography)) if (!(px(type.fontSize) >= 11)) problems.push(`글자 ${name}의 fontSize가 11px보다 작거나 px이 아니다`)
  if (!(px(spacing['target-min']) >= 44)) problems.push('spacing.target-min이 44px보다 작거나 없다')

  if (!rules.length) problems.push('번호 붙은 규칙이 없다(`- **COL-1** 글 [근거]`)')
  for (const line of body.match(/^- \*\*[A-Z]{2,}-.*$/gm) ?? []) if (!designRules(line).length) problems.push(`번호의 꼴이 다르다: ${line.slice(0, 40)}`)
  for (const id of new Set(ids.filter((id, i) => ids.indexOf(id) !== i))) problems.push(`번호가 겹친다: ${id}`)
  // 공통 번호를 빼면 잰 결과가 이어지지 않는다. 주인이 뺄 수 있으므로 막지 않고 알린다
  const dropped = droppedIds(body)
  const gone = commonIds().filter(id => !ids.includes(id) && !dropped.includes(id))
  if (gone.length) notes.push(`없는 공통 번호: ${gone.join(', ')}. 일부러 뺐으면 본문에 \`- 뺀 규칙 ${gone[0]}: <까닭>\`을 적는다`)
  const groups = new Set(ids.map(id => id.split('-')[0]))
  for (const id of new Set(body.match(/\b[A-Z]{2,3}-[A-Z]?\d+\b/g))) if (groups.has(id.split('-')[0]) && !ids.includes(id) && !dropped.includes(id)) problems.push(`없는 규칙을 가리킨다: ${id}`)
  // 근거: 본문이 `[이름 …]`으로 뜻을 적은 것, 주소를 단 링크, 주인의 결정. 대괄호 하나에 여럿이면 `;`로 나눈다.
  // 줄 끝에 이어진 대괄호만 근거다. 글 속의 `[저장]` 같은 말은 보지 않는다
  const named = new Set([...body.matchAll(/`\[([^\]\s]+)[^\]]*\]`/g)].map(m => m[1]))
  const sources = { official: 0, common: 0, ours: 0, owner: 0 }
  for (const [id, rule] of rules) {
    const found = [.../(?:\s*\[[^\]]+\](?:\([^)\s]+\))?)+[.\s]*$/.exec(rule)?.[0].matchAll(/\[([^\]]+)\](\(https:\/\/[^)]+\))?/g) ?? []].flatMap(([, inside, url]) => (url ? ['주소'] : inside.split(/;\s*/).map(part => (/^결정 D\d+/.test(part) ? '결정' : part.split(' ')[0]))))
    const unknown = found.filter(name => !['주소', '결정'].includes(name) && !named.has(name))
    if (!found.length) problems.push(`근거가 없다: ${id}`)
    for (const name of unknown) problems.push(`${id}: 근거 [${name}]의 뜻을 본문에 적지 않았다`)
    sources[found.includes('결정') ? 'owner' : found.some(name => !['공통', '제안'].includes(name)) ? 'official' : found.includes('공통') ? 'common' : 'ours']++
  }
  if (!/https:\/\//.test(body)) problems.push('공식 문서의 주소가 본문에 없다')
  return { rules, problems, notes, sources, low: Math.min(...low) }
}

/** 쪽 안에서 돈다. 키보드가 올라온 높이에서 입력칸마다 초점을 주고, 그 자리에 다른 것이 덮였거나 화면 밖이면 센다. */
function coveredInputs() {
  const typing = [...document.querySelectorAll('input:not([type=hidden],[type=checkbox],[type=radio],[type=button],[type=submit],[type=file],[type=range],[type=color]),textarea')]
  return typing.filter(el => !el.disabled && el.checkVisibility({ visibilityProperty: true })).filter(el => {
    el.focus()
    const r = el.getBoundingClientRect(), top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)
    return !(top && (top === el || el.contains(top)))
  }).map(el => el.name || el.id || el.placeholder || el.type)
}

/** 쪽 안에서 돈다. 화면 하나의 숫자와 고칠 자리의 보기를 돌려준다. */
function inspect(touching) {
  const vw = document.documentElement.clientWidth
  const all = [...document.body.querySelectorAll('*')].filter(el => !['SCRIPT', 'STYLE', 'TEMPLATE', 'NOSCRIPT', 'BR'].includes(el.tagName))
  const css = new Map(), style = el => css.get(el) ?? css.set(el, getComputedStyle(el)).get(el)
  const shown = all.filter(el => {
    const r = el.getBoundingClientRect()
    return r.width > 1 && r.height > 1 && el.checkVisibility({ opacityProperty: true, visibilityProperty: true })
  })
  const parents = function* (el) { for (let p = el.parentElement; p && p !== document.body; p = p.parentElement) yield p }
  const examples = []
  const name = el => {
    const label = (el.getAttribute('aria-label') || el.textContent || '').trim().replace(/\s+/g, ' ').slice(0, 24)
    const own = el.tagName.toLowerCase() + (el.id ? `#${el.id}` : '') + (typeof el.className === 'string' && el.className.trim() ? '.' + el.className.trim().split(/\s+/).slice(0, 2).join('.') : '')
    return label ? `${own} "${label}"` : own
  }
  const count = (kind, found) => {
    for (const [el, why] of found.slice(0, 3)) examples.push(`${kind}: ${name(el)} ${why}`)
    return found.length
  }
  const hides = value => value === 'hidden' || value === 'clip'
  const texts = shown.map(el => [el, [...el.childNodes].filter(n => n.nodeType === 3 && n.data.trim())]).filter(([, nodes]) => nodes.length)

  // 넘침: 가로 스크롤 상자나 넘침을 숨기는 상자 안, 화면 밖에 접어 둔 fixed 요소는 뺀다
  const overflow = shown.flatMap(el => {
    const r = el.getBoundingClientRect()
    if (r.right + scrollX <= vw + 1) return []
    if (r.left >= vw && [el, ...parents(el)].some(p => style(p).position === 'fixed')) return []
    for (const p of parents(el)) if (style(p).overflowX !== 'visible') return []
    return [[el, `+${Math.round(r.right + scrollX - vw)}px`]]
  })

  // 잘림: 글 줄의 일부만 보이면 센다. 말줄임을 정한 것과 통째로 접어 둔 글은 뺀다
  const clipped = texts.flatMap(([el, nodes]) => {
    const chain = [el, ...parents(el)]
    if (chain.some(p => style(p).textOverflow === 'ellipsis' || style(p).webkitLineClamp !== 'none')) return []
    const lines = nodes.flatMap(node => { const range = document.createRange(); range.selectNodeContents(node); return [...range.getClientRects()] })
    for (const p of chain) {
      const { overflowX, overflowY } = style(p)
      if (!hides(overflowX) && !hides(overflowY)) { if (overflowX !== 'visible' || overflowY !== 'visible') return []; continue }
      const box = p.getBoundingClientRect()
      if (box.width <= 1 || box.height <= 1) return []
      const slack = r => Math.max(2, r.height * 0.25) // 줄 높이가 좁으면 글자 상자가 조금 넘어도 글은 다 보인다
      const cut = r => (hides(overflowX) && (r.right > box.right + 1 || r.left < box.left - 1)) || (hides(overflowY) && (r.bottom > box.bottom + slack(r) || r.top < box.top - slack(r)))
      const seen = r => r.right > box.left + 1 && r.left < box.right - 1 && r.bottom > box.top + 1 && r.top < box.bottom - 1
      if (lines.some(cut)) return lines.some(seen) ? [[el, `${Math.round(box.width)}×${Math.round(box.height)} 상자에 잘림`]] : []
    }
    return []
  })

  // 대비: WCAG 2 AA(4.5, 큰 글자 3). 뒤가 그림이나 그라데이션이면 판정하지 않고 skipped로 센다
  const pen = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true })
  const cache = new Map()
  const rgba = value => {
    if (!cache.has(value)) {
      pen.clearRect(0, 0, 1, 1); pen.fillStyle = value; pen.fillRect(0, 0, 1, 1)
      const [r, g, b, a] = pen.getImageData(0, 0, 1, 1).data
      cache.set(value, [r, g, b, a / 255])
    }
    return cache.get(value)
  }
  const over = ([r, g, b, a], under) => [r, g, b].map((c, i) => c * a + under[i] * (1 - a))
  const light = c => { const [r, g, b] = c.map(v => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4); return 0.2126 * r + 0.7152 * g + 0.0722 * b }
  const picture = el => /^(IMG|VIDEO|CANVAS|PICTURE|IFRAME)$/.test(el.tagName) || el instanceof SVGElement || style(el).backgroundImage !== 'none'
  // 뒤에 깔린 요소들(위에서 아래로)의 색을 흰 바탕까지 겹친다. 그림을 만나면 null
  const backdrop = layers => {
    const stack = []
    for (const el of layers) {
      if (picture(el)) return null
      const color = rgba(style(el).backgroundColor)
      if (color[3] > 0) stack.push(color)
      if (color[3] === 1) break
    }
    return stack.reduceRight((under, color) => over(color, under), [255, 255, 255])
  }
  let skipped = 0
  const contrast = texts.flatMap(([el]) => {
    if (el instanceof SVGElement || el.closest('[disabled],[aria-disabled="true"]')) return []
    const s = style(el), size = parseFloat(s.fontSize), need = size >= 24 || (size >= 18.66 && Number(s.fontWeight) >= 700) ? 3 : 4.5
    const ink = [...rgba(s.color)]
    for (const p of [el, ...parents(el)]) ink[3] *= Number(style(p).opacity)
    const ratio = layers => {
      const under = backdrop(layers)
      if (!under) return null
      const [a, b] = [light(over(ink, under)), light(under)]
      return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)
    }
    let got = ratio([el, ...parents(el), document.body, document.documentElement])
    if (got !== null && got < need) {
      // 겹쳐 놓은 요소가 실제 바탕일 수 있다: 떨어진 것만 그 자리의 쌓인 순서로 다시 본다
      el.scrollIntoView({ block: 'center', behavior: 'instant' })
      const r = el.getBoundingClientRect(), stack = document.elementsFromPoint(r.left + r.width / 2, r.top + r.height / 2)
      if (stack.includes(el)) got = ratio(stack.slice(stack.indexOf(el)))
    }
    if (got === null) { skipped++; return [] }
    return got < need ? [[el, `${got.toFixed(2)} < ${need}`]] : []
  })
  scrollTo(0, 0)

  // 누르는 영역: WCAG 2.5.8. 24px보다 작고, 지름 24px 원이 이웃과 겹치면 센다. 글 속 링크는 뺀다
  const box = el => [el, ...(el.labels ?? [])].map(e => e.getBoundingClientRect()).reduce((a, b) => (a.width * a.height >= b.width * b.height ? a : b))
  const buttons = shown.filter(el => el.matches('a[href],button,input,select,textarea,summary,[role=button],[role=link],[role=checkbox],[role=radio],[role=switch],[role=tab],[role=menuitem],[role=option]'))
    .filter(el => !(style(el).display === 'inline' && [...el.parentElement.childNodes].some(n => n.nodeType === 3 && n.data.trim())))
    .map(el => ({ el, r: box(el) }))
  const small = r => r.width < 24 || r.height < 24
  const targets = buttons.filter(({ el, r }) => small(r) && buttons.some(o => {
    if (o.el === el || o.el.contains(el) || el.contains(o.el)) return false
    const x = r.left + r.width / 2, y = r.top + r.height / 2
    if (small(o.r)) return Math.hypot(o.r.left + o.r.width / 2 - x, o.r.top + o.r.height / 2 - y) < 24
    return Math.hypot(Math.max(o.r.left - x, 0, x - o.r.right), Math.max(o.r.top - y, 0, y - o.r.bottom)) < 12
  })).map(({ el, r }) => [el, `${Math.round(r.width)}×${Math.round(r.height)}`])

  const touch = buttons.filter(({ r }) => r.width < 44 || r.height < 44).map(({ el, r }) => [el, `${Math.round(r.width)}×${Math.round(r.height)}`])

  // 줄 맞춤: 이웃한 형제의 왼쪽(위아래로 쌓임)이나 위쪽(옆으로 놓임)이 1px 넘게 4px까지 어긋나고 가운데와 끝도 안 맞으면 센다
  const near = d => Math.abs(d) > 1 && Math.abs(d) <= 4
  const misaligned = shown.flatMap(el => {
    const prev = el.previousElementSibling
    if (!prev || !shown.includes(prev) || [el, prev].some(e => e instanceof SVGElement || /^inline$|^table/.test(style(e).display) || /absolute|fixed/.test(style(e).position))) return []
    if (/baseline/.test(style(el.parentElement).alignItems)) return []
    const a = prev.getBoundingClientRect(), b = el.getBoundingClientRect()
    const off = b.top >= a.bottom - 1 ? [b.left - a.left, b.right - a.right] : b.left >= a.right - 1 ? [b.top - a.top, b.bottom - a.bottom] : null
    return off && near(off[0]) && Math.abs(off[1]) > 1 && Math.abs(off[0] + off[1]) > 2 ? [[el, `${off[0].toFixed(1)}px`]] : []
  })

  const kinds = values => new Set(values).size
  return {
    numbers: {
      overflow: count('넘침', overflow), clipped: count('잘림', clipped), contrast: count('대비', contrast), targets: count('누르는 영역', targets), touch: touching ? count('44px 미만', touch) : null,
      misaligned: count('줄 맞춤', misaligned), cls: Math.round((window.__cls ?? 0) * 1000) / 1000, skipped,
      sizes: kinds(texts.map(([el]) => Math.round(parseFloat(style(el).fontSize) * 10))), fonts: kinds(texts.map(([el]) => style(el).fontFamily.split(',')[0])),
      colors: kinds([...texts.map(([el]) => style(el).color), ...shown.map(el => style(el).backgroundColor).filter(c => rgba(c)[3] > 0)]),
    },
    examples,
  }
}

const USAGE = `usage: measure.mjs before|after|ref --task <KEY> [--from <Playwright가 있는 폴더>] [--setup <파일.mjs>] [--theme light|dark] [--base <커밋>] <이름>=<URL>...
       measure.mjs blind --task <KEY>
       measure.mjs pick --task <KEY> --by model|owner [--why <글>] A|B|same
       measure.mjs start apple|google|microsoft|ibm|guide
       measure.mjs check [<DESIGN.md>]`
const say = text => process.stdout.write(`${text}\n`)
const fail = message => { process.stderr.write(`measure.mjs: ${message}\n`); process.exit(2) }
const read = path => (existsSync(path) ? JSON.parse(readFileSync(path, 'utf8')) : null)
const write = (path, value) => { mkdirSync(dirname(path), { recursive: true }); writeFileSync(path, `${JSON.stringify(value, null, 1)}\n`) }
const git = (...args) => { try { return execFileSync('git', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'], maxBuffer: 1 << 28 }) } catch { return null } }
class Unmeasured extends Error {}
const pageOf = url => {
  const { protocol, pathname, search, hash } = new URL(url)
  // 파일로 연 쪽은 이 PC의 경로를 기록에 남기지 않는다
  return (protocol === 'file:' ? `/${basename(pathname)}` : pathname) + search + hash
}
/** 커밋하는 기록에 적을 쪽: 주소의 물음표와 `#` 뒤에는 토큰이나 개인 값이 있을 수 있다. */
const pathOf = page => page.replace(/[?#].*$/s, '')

/** 커밋하는 기준 화면의 기록: 쪽의 경로와 숫자만 남긴다. 잰 폴더, 준비 파일, 전체 URL, 화면의 글은 남기지 않는다. */
export const publicShots = ({ conditions: { browser, theme }, head, screens }) => ({
  conditions: { browser, theme },
  head,
  screens: screens.map(({ page, name, width, theme, device, loose, numbers }) => ({ page: pathOf(page), name, width, theme, device, ...(loose && { loose }), numbers })),
})

/** 쓰는 기기를 적는 문서들: 산출물 인덱스의 화면설계서(D04) 원천, 다음은 `DESIGN.md`. */
function devices() {
  const index = '.fullops/docs/deliverables/README.md'
  const row = (existsSync(index) ? readFileSync(index, 'utf8') : '').split('\n').find(line => /^\|\s*D04\s*\|/.test(line)) ?? ''
  const sources = [...[...row.matchAll(/`([^`\s]+)[^`]*`/g)].map(m => join('.fullops', m[1])), 'DESIGN.md']
  const files = sources.filter(existsSync).flatMap(path => (statSync(path).isDirectory() ? readdirSync(path, { recursive: true }).map(f => join(path, f)).filter(f => f.endsWith('.md')).sort() : [path]))
  const found = files.map(file => [file, deviceRows(readFileSync(file, 'utf8'))]).filter(([, rows]) => rows.length)
  if (found.length > 1) say(`쓰는 기기가 여러 문서에 있다(${found.map(f => f[0]).join(', ')}). 앞의 것을 쓴다. 한 곳만 남긴다.`)
  const home = found[0]?.[0] ?? (/\.md$/.test(sources[0]) ? sources[0] : join(sources[0], 'screens.md'))
  return { rows: found[0]?.[1] ?? [], home: home.replaceAll('\\', '/') }
}

/** 값이 없을 때: 적을 자리와 모양, 정할 단서를 낸다. */
function askDevice(home, page) {
  const styled = (git('grep', '-lE', '--untracked', '@media[^{]*(max|min)-width|["\' ](sm|md):[a-z-]', '--', ...['svelte', 'css', 'scss', 'less', 'tsx', 'jsx', 'vue', 'html', 'tmpl'].map(ext => `*.${ext}`)) ?? '').split('\n').filter(f => f && !f.startsWith('.fullops/'))
  say(`${page ? `${page}의 ` : ''}쓰는 기기가 적혀 있지 않다. 화면을 고치기 전에 ${home}에 먼저 적는다(새 문서면 머리글은 fullops doc stamp로 단다):
| 화면 | 쓰는 기기 | 정한 이 | 근거 |
|---|---|---|---|
| 전체 | <${Object.keys(DEVICES).join(' 또는 ')}> | 에이전트 | <한 줄> |
단서: ${styled.length ? `폭에 따라 달라지는 스타일이 있는 파일 ${styled.length}개(${styled.slice(0, 3).join(', ')})` : '폭에 따라 달라지는 스타일을 찾지 못했다'}. 제품 설명과 설계문서도 본다.
근거가 있으면 정해 적고 계속한다. 근거가 없거나 서로 어긋날 때만 사람에게 한 번 묻고 정한 이를 사람으로 적는다. 답 없이 끝내면 완료 보고에 이 줄을 적는다:
화면 견주기: 못 잼(쓰는 기기가 정해지지 않았다)`)
}

/** 레포의 Playwright로 연 브라우저와 axe 소스. 없는 것을 설치하지 않는다. */
async function tools(from) {
  const require = createRequire(join(resolve(from), 'noop.js'))
  const load = names => { for (const name of names) try { return require(name) } catch { /* 다음 이름 */ } }
  const chromium = load(['playwright', 'playwright-core', '@playwright/test'])?.chromium
  if (!chromium) throw new Unmeasured('--from 폴더에 Playwright가 없다')
  let browser
  for (const options of [{}, { channel: 'chrome' }, { channel: 'msedge' }]) try { browser = await chromium.launch(options); break } catch { /* 다음 브라우저 */ }
  if (!browser) throw new Unmeasured('Playwright가 띄울 브라우저가 없다')
  return { browser, axe: load(['axe-core'])?.source }
}

async function shoot(pages, { from, setup, theme }, dir, rows) {
  const { browser, axe } = await tools(from)
  const prepare = setup && (await import(pathToFileURL(resolve(setup)).href)).default
  rmSync(dir, { recursive: true, force: true })
  mkdirSync(dir, { recursive: true })
  const screens = []
  try {
    for (const [name, url] of pages) for (const width of DEVICES[deviceOf(rows, pageOf(url))][0]) {
      const device = deviceOf(rows, pageOf(url)), height = HEIGHT[width]
      const context = await browser.newContext({ viewport: { width, height }, colorScheme: theme, reducedMotion: 'reduce', locale: 'ko-KR', timezoneId: 'Asia/Seoul' })
      const page = await context.newPage()
      await page.addInitScript(() => new PerformanceObserver(list => { for (const e of list.getEntries()) if (!e.hadRecentInput) window.__cls = (window.__cls ?? 0) + e.value }).observe({ type: 'layout-shift', buffered: true }))
      const loaded = await prepare?.(page, { name, url, width })
      try { await page.goto(url, { waitUntil: 'load', timeout: 30000 }) } catch (error) { throw new Unmeasured(`${pathOf(pageOf(url))}을 열지 못했다: ${error.message.split('\n')[0].replaceAll(url, '')}`) }
      await page.waitForLoadState('networkidle', { timeout: 3000 }).catch(() => {}) // 연결을 열어 두는 쪽은 끝나지 않는다
      await loaded?.()
      await page.evaluate(() => document.fonts.ready.then(() => new Promise(done => setTimeout(done, 300))))
      const [tall, top] = await page.evaluate(() => [document.documentElement.scrollHeight, scrollY])
      const clip = { x: 0, y: Math.max(0, Math.min(top, tall - SHOT_HEIGHT)), width, height: Math.min(tall, SHOT_HEIGHT) }
      await page.screenshot({ path: join(dir, `${name}-${width}.png`), fullPage: true, clip, animations: 'disabled' })
      let violations = []
      const { numbers, examples } = await page.evaluate(inspect, device === '모바일 전용' && width === 390)
      Object.assign(numbers, { axe: null, zoomed: null, covered: null })
      if (axe) {
        await page.evaluate(axe)
        // 대비와 누르는 영역은 위에서 세었다
        const found = violations = await page.evaluate(async () => (await window.axe.run({ runOnly: ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'], rules: { 'color-contrast': { enabled: false }, 'target-size': { enabled: false } } })).violations.map(v => [v.id, v.nodes.length, v.nodes[0].target.join(' ')]))
        numbers.axe = found.reduce((sum, [, n]) => sum + n, 0)
        for (const [id, , at] of found.slice(0, 3)) examples.push(`axe ${id}: ${at}`)
      }
      if (width === 1280) {
        // 200% 확대는 폭과 높이가 반인 창과 같다
        await page.setViewportSize({ width: width / 2, height: height / 2 })
        const zoomed = await page.evaluate(inspect)
        numbers.zoomed = zoomed.numbers.clipped
        examples.push(...zoomed.examples.filter(line => line.startsWith('잘림')).map(line => `200% 확대 ${line}`))
      }
      if (device === '모바일 전용' && width === 390) {
        await page.setViewportSize({ width, height: height - KEYBOARD })
        const covered = await page.evaluate(coveredInputs)
        numbers.covered = covered.length
        examples.push(...covered.slice(0, 3).map(name => `키보드에 가림: ${name}`))
      }
      screens.push({ page: pageOf(url), name, width, theme, device, ...(device === '모바일 전용' && width === 1280 && { loose: true }), numbers, examples, axe: violations })
      await context.close()
    }
    const shots = { conditions: { browser: browser.version(), theme, from, setup: setup ?? null }, pages, head: git('rev-parse', 'HEAD')?.trim() ?? null, screens }
    write(join(dir, 'shots.json'), dir === REF ? publicShots(shots) : shots)
    return shots
  } finally { await browser.close() }
}

/** 과제가 바꾼 화면 파일(시험과 `.fullops/` 제외)에 바로 쓴 색과 간격. 전은 기준 커밋, 후는 작업 트리다. */
function sourceCounts(base) {
  const names = base && git('diff', '--name-only', '--relative', '--no-renames', base)
  if (typeof names !== 'string') return [{}, {}]
  const files = [...new Set(`${names}\n${git('ls-files', '--others', '--exclude-standard') ?? ''}`.split('\n'))]
    .filter(f => /\.(svelte|css|scss|less|tsx|jsx|vue|html|tmpl)$/i.test(f) && !/^\.fullops\/|\.(test|spec)\./.test(f))
  const total = texts => texts.map(text => rawStyles(text ?? '')).reduce((a, b) => ({ colors: a.colors + b.colors, raw: a.raw + b.raw, tokens: a.tokens + b.tokens }), { colors: 0, raw: 0, tokens: 0 })
  const [old, now] = [total(files.map(f => git('show', `${base}:./${f}`))), total(files.map(f => (existsSync(f) ? readFileSync(f, 'utf8') : '')))]
  // 간격·글꼴 토큰을 쓰는 곳이 전에도 후에도 없으면 벗어났다고 말할 기준이 없다
  const scaled = old.tokens + now.tokens > 0
  return [old, now].map(t => ({ offtoken: t.colors, offscale: scaled ? t.raw : null }))
}

function report(key, qa, raw, before, after, base) {
  const [oldSource, newSource] = sourceCounts(base)
  const same = before && before.conditions.browser === after.conditions.browser
  if (before && !same) say(`전후의 브라우저가 달라 견주지 않는다(${before.conditions.browser} / ${after.conditions.browser}). 전을 다시 찍는다.`)
  const pair = shot => (same ? before.screens.find(b => b.name === shot.name && b.width === shot.width && b.page === shot.page && b.theme === shot.theme && b.device === shot.device) : undefined)
  const moved = after.screens.find(shot => before?.screens.some(b => b.page === shot.page && b.device !== shot.device))
  if (moved) say(`${moved.page}의 쓰는 기기 값이 전을 잴 때와 다르다. 기준 커밋을 띄워 전을 다시 찍는다.`)
  const screens = after.screens.map(shot => {
    const old = pair(shot)
    return { page: pathOf(shot.page), name: shot.name, width: shot.width, theme: shot.theme, device: shot.device, ...(shot.loose && { loose: true }), before: old ? { ...old.numbers, ...oldSource } : null, after: { ...shot.numbers, ...newSource } }
  })
  const path = join(qa, 'ui.json'), last = read(path)
  const round = last?.base === base ? last.round + 1 : 0
  const ids = isFile('DESIGN.md') ? linkedIds(readFileSync('DESIGN.md', 'utf8')) : []
  const rules = ids.length ? byRule(ids, after.screens.map(s => ({ ...s, numbers: { ...s.numbers, ...newSource } }))) : null
  write(path, { v: 1, key, round, base, browser: after.conditions.browser, screens, ...(rules && { rules: { broken: Object.fromEntries(rules.broken.map(r => [r.id, r.count])) } }) })
  const main = after.screens[0].name
  const widths = screens.filter(s => s.name === main).map(s => s.width)
  for (const width of widths) for (const side of ['before', 'after']) {
    const from = join(raw, side, `${main}-${width}.png`), to = join(qa, `${main}-${width}-${side}.png`)
    if (side === 'after' || screens.some(s => s.name === main && s.width === width && s.before)) copyFileSync(from, to)
    else rmSync(to, { force: true })
  }

  const ref = read(join(REF, 'shots.json'))
  const models = ref && [...new Set(ref.screens.map(s => s.width))]
  const cell = v => (typeof v === 'number' ? String(v) : '못 잼')
  say(`| 항목(기준) | ${screens.map(s => `${s.name} ${s.width}${s.loose ? '(크게 깨진 것만)' : ''}`).join(' | ')} |${ref ? ` 기준 화면 ${models.join('/')} |` : ''}`)
  say(`|---|${'---|'.repeat(screens.length + (ref ? 1 : 0))}`)
  const quiet = { '모두 0': [], '못 잼': [] }
  for (const [k, label, limit] of [...METRICS, ...INFO]) {
    const values = screens.flatMap(s => [s.before?.[k] ?? s.after[k], s.after[k]])
    const fold = values.every(v => v === 0) ? '모두 0' : values.every(v => typeof v !== 'number') ? '못 잼' : null
    if (fold) { quiet[fold].push(label); continue }
    const cells = screens.map(s => `${s.before ? `${cell(s.before[k])} → ` : ''}${cell(s.after[k])}${judge(s.before, s.after, s.loose).worse.includes(k) ? ' 나빠짐' : ''}`)
    const bar = limit === undefined ? '참고' : limit === null ? '늘지 않음' : `${limit} 이하`
    const model = ref && models.map(w => { const v = ref.screens.find(s => s.width === w)?.numbers[k]; return v === undefined ? '-' : cell(v) }).join('/')
    say(`| ${label}(${bar}) | ${cells.join(' | ')} |${ref ? ` ${model} |` : ''}`)
  }
  say('')
  for (const [what, labels] of Object.entries(quiet)) if (labels.length) say(`${what}: ${labels.join(', ')}`)

  const verdicts = screens.map(s => judge(s.before, s.after, s.loose))
  const worse = [...new Set(verdicts.flatMap(v => v.worse))], left = [...new Set(verdicts.flatMap(v => v.left))]
  const label = keys => keys.map(k => METRICS.find(m => m[0] === k)[1]).join(', ')
  const done = !worse.length && !left.length, stop = done || round >= MAX_FIXES
  if (!done) {
    const total = k => screens.reduce((sum, s) => sum + (s.after[k] ?? 0), 0)
    say(`\n많이 모자란 것부터: ${[...new Set([...worse, ...left])].sort((a, b) => total(b) - total(a)).map(k => `${METRICS.find(m => m[0] === k)[1]} ${total(k)}`).join(', ')}`)
    for (const line of [...new Set(after.screens.flatMap(s => s.examples))].slice(0, 12)) say(`- ${line}`)
    say(stop ? `\n${MAX_FIXES}번 고쳤다. 더 고치지 말고 남은 까닭을 아래 줄에 적는다.` : `\n이 과제가 바꾼 자리를 고치고 다시 잰다(${round}/${MAX_FIXES}번 고침).`)
  }
  if (rules?.broken.length) say(`\n어긴 디자인 규칙(DESIGN.md. 수는 화면과 폭을 더한 것):\n${rules.broken.map(r => `- ${r.id}: ${r.why}`).join('\n')}`)
  if (stop) {
    const verdict = done ? '통과' : [worse.length && `나빠짐 ${label(worse)}(<까닭>)`, left.length && `남음 ${label(left)}(<까닭>)`].filter(Boolean).join(', ')
    say(`\n완료 보고에 적을 줄:\n화면 견주기: ${verdict}, 고친 횟수 ${round}, 기록 qa/ui.json`)
    say(`qa/report.md에 붙일 그림:\n${widths.flatMap(w => ['before', 'after'].map(side => `${main}-${w}-${side}.png`)).filter(f => existsSync(join(qa, f))).map(f => `![${f}](${f})`).join(' ')}`)
    if (rules) {
      const list = ids => [...new Set(ids.map(id => id.split('-')[0]))].map(group => `${group} ${ids.filter(id => id.startsWith(`${group}-`)).map(id => id.slice(group.length + 1)).join('·')}`).join(', ') || '없음'
      say(`\n눈으로 볼 것(수가 0인 것도 일부만 잰 것이다): ${list(rules.look)}`)
      if (rules.hints.length) say(`먼저 볼 것: ${rules.hints.join(', ')}`)
      say(`qa/report.md에 적을 줄(보지 않은 규칙을 지킨 것으로 적지 않는다):\n디자인 규칙: 잰 수로 어김 ${rules.broken.map(r => `${r.id}(<까닭>)`).join(', ') || '없음'} | 눈으로 보고 지킴 <번호> | 눈으로 보고 어김 <번호(자리, 까닭)> | 해당 없음 <번호> | 보지 않음 <번호>`)
    }
  }
}

/** 샘플이나 빈 틀로 `DESIGN.md`를 만든다. 있는 파일은 덮지 않는다. */
function start(sample) {
  const from = sampleOf(sample), sources = join(from, 'sources.md')
  const files = [['DESIGN.md', join(from, 'DESIGN.md')], ...(existsSync(sources) ? [['DESIGN.sources.md', sources]] : [])]
  if (!isFile(files[0][1])) fail(`샘플 ${sample}이 없다. 플러그인을 다시 설치한다`)
  const taken = files.map(f => f[0]).filter(existsSync)
  if (taken.length) fail(`이미 있는 파일은 덮지 않는다: ${taken.join(', ')}. 있는 것을 정본으로 쓴다`)
  // 출처 목록은 이름을 바꿔 옆에 두므로 가리키는 말도 맞춘다
  for (const [to, path] of files) writeFileSync(to, readFileSync(path, 'utf8').replaceAll('`sources.md`', '`DESIGN.sources.md`'), { flag: 'wx' })
  say(`만들었다: ${files.map(f => f[0]).join(', ')}. 다음은 design-md.md의 차례를 따른다.`)
}

function check(file) {
  if (!isFile(file)) fail(`${file}: 그런 파일이 없다`)
  const { rules, problems, notes = [], sources, low } = checkDesign(readFileSync(file, 'utf8'))
  say(`${file}: 규칙 ${rules.length}개${sources ? `(공식 문서 ${sources.official}, 주인의 결정 ${sources.owner}, 공통 ${sources.common}, 제안 ${sources.ours}), 가장 낮은 글자 대비 ${low.toFixed(2)}` : ''}`)
  say(problems.length ? problems.map(p => `- ${p}`).join('\n') : '문제 없음')
  for (const note of notes) say(`알림: ${note}`)
  if (problems.length) process.exitCode = 1
}

function blind(qa, raw) {
  const screens = read(join(qa, 'ui.json'))?.screens.filter(s => s.before) ?? [], main = screens[0]?.name
  const widths = screens.filter(s => s.name === main).map(s => s.width)
  const file = (side, width) => join(qa, `${main}-${width}-${side}.png`)
  if (!main || !widths.every(w => existsSync(file('before', w)) && existsSync(file('after', w)))) fail('전후 그림이 함께 있어야 한다(before와 after를 먼저 찍는다)')
  const sides = randomInt(2) ? { A: 'before', B: 'after' } : { A: 'after', B: 'before' }
  const dir = join(raw, 'blind')
  rmSync(dir, { recursive: true, force: true })
  mkdirSync(dir, { recursive: true })
  for (const [mark, side] of Object.entries(sides)) for (const width of widths) copyFileSync(file(side, width), join(dir, `${mark}-${width}.png`))
  write(join(raw, 'blind-key.json'), sides) // 보는 이에게 이 파일의 자리를 알리지 않는다
  say(`Purpose: review. read only. 같은 화면의 시안 A와 B를 견준다. 아래 그림만 열고 다른 파일은 열지 않는다. 어느 쪽이 새것인지는 알려 주지 않는다.
${['A', 'B'].flatMap(mark => widths.map(w => `- ${resolve(dir, `${mark}-${w}.png`)}`)).join('\n')}
질문마다 A, B, 같음 가운데 하나를 고르고 까닭을 화면의 자리로 한 줄씩 적는다.
1. 먼저 눈에 들어오는 것이 분명한가 2. 여백과 크기에 리듬이 있는가 3. 흔한 틀 같지 않은가 4. 제품의 분위기와 맞는가
마지막 줄은 \`고름: A\`, \`고름: B\`, \`고름: same\` 가운데 하나다.`)
}

function pick(key, qa, raw, by, why, choice) {
  const sides = read(join(raw, 'blind-key.json')) ?? fail('blind를 먼저 실행한다')
  const picked_new = choice === 'same' ? null : sides[choice] === 'after'
  const at = Math.floor(Date.now() / 1000)
  if (by === 'owner') {
    const common = git('rev-parse', '--path-format=absolute', '--git-common-dir')?.trim()
    mkdirSync(dirname(OWNER_PICKS), { recursive: true })
    appendFileSync(OWNER_PICKS, `${JSON.stringify({ at, repo: basename(dirname(common ?? resolve('x'))), key, picked_new })}\n`)
  } else write(join(qa, 'blind.json'), { at, by, picked_new, why: why ?? '' })
  say(`고른 쪽: ${picked_new === null ? '같음' : picked_new ? '후' : '전'}. 기록 ${by === 'owner' ? OWNER_PICKS : join(qa, 'blind.json')}`)
}

async function main() {
  let opt, rest
  try {
    ({ values: opt, positionals: rest } = parseArgs({ allowPositionals: true, options: Object.fromEntries(['task', 'from', 'setup', 'theme', 'base', 'by', 'why'].map(name => [name, { type: 'string' }])) }))
  } catch (error) { fail(`${error.message}\n${USAGE}`) }
  const [command, ...args] = rest
  if (command === 'check') return check(args[0] ?? 'DESIGN.md')
  const samples = ['apple', 'google', 'microsoft', 'ibm', 'guide']
  if (!['before', 'after', 'ref', 'blind', 'pick', 'start'].includes(command) || (command === 'start' ? !samples.includes(args[0]) : command !== 'ref' && !/^[A-Za-z0-9][\w.-]*$/.test(opt.task ?? ''))) fail(USAGE)
  if (!existsSync('.fullops')) fail('레포 루트에서 실행한다')
  if (command === 'start') return start(args[0])
  const qa = join('.fullops/tasks', opt.task ?? '', 'qa'), raw = join(qa, 'raw', 'ui')
  if (command === 'blind') return blind(qa, raw)
  if (command === 'pick') return ['model', 'owner'].includes(opt.by) && ['A', 'B', 'same'].includes(args[0]) ? pick(opt.task, qa, raw, opt.by, opt.why, args[0]) : fail(USAGE)

  const before = command === 'after' ? read(join(raw, 'before', 'shots.json')) : null
  const given = args.map(arg => /^([\w-]+)=(.+)$/.exec(arg)?.slice(1) ?? fail(`<이름>=<URL> 꼴이 아니다: ${arg}`))
  const pages = given.length ? given : before?.pages // 후는 전과 같은 쪽과 조건이 기본이다
  if (!pages && command !== 'before') fail(USAGE)
  const { rows, home } = devices()
  const unknown = (pages ?? [['', 'http://x/']]).find(([, url]) => !deviceOf(rows, pageOf(url)))
  if (unknown) return askDevice(home, rows.length && pages ? pageOf(unknown[1]) : '')
  if (command === 'before') for (const device of new Set((pages ?? [['', 'http://x/']]).map(([, url]) => deviceOf(rows, pageOf(url))))) say(`쓰는 기기: ${device}(${home}). 폭 ${DEVICES[device][0].join(', ')}. 눈으로 볼 것: ${DEVICES[device][1]}`)
  if (!pages) return
  const was = before?.conditions ?? {}
  const conditions = { from: opt.from ?? was.from ?? '.', setup: opt.setup ?? was.setup ?? undefined, theme: opt.theme ?? was.theme ?? 'light' }
  try {
    const shots = await shoot(pages, conditions, command === 'ref' ? REF : join(raw, command), rows)
    if (command === 'after') report(opt.task, qa, raw, before, shots, opt.base ?? before?.head ?? null)
    else say(`찍고 쟀다: ${shots.screens.map(s => `${s.name}-${s.width}`).join(', ')}`)
  } catch (error) {
    if (!(error instanceof Unmeasured)) throw error
    say(`화면 견주기: 못 잼(${error.message})`)
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === realpathSync(fileURLToPath(import.meta.url))) await main()
