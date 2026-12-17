// 配布する exe に入る Rust の依存クレートの一覧を作る (Windows 向けの release ビルドで使う、通常の依存だけ)。
// 使い方: node tools/third_party.js <cargo metadata の JSON> [--summary | --out <THIRD-PARTY-LICENSES.txt>]
const fs = require('fs');
const path = require('path');
const [metaPath, mode, out] = process.argv.slice(2);
const meta = JSON.parse(fs.readFileSync(metaPath, 'utf8'));
const pkgs = new Map(meta.packages.map(p => [p.id, p]));
const nodes = new Map(meta.resolve.nodes.map(n => [n.id, n]));
// ルートから、ビルド用・テスト用ではない依存だけをたどる
const seen = new Set();
const stack = [meta.resolve.root];
while (stack.length) {
  const id = stack.pop();
  if (seen.has(id)) continue;
  seen.add(id);
  for (const d of nodes.get(id).deps) {
    if (d.dep_kinds.some(k => k.kind === null)) stack.push(d.pkg);
  }
}
seen.delete(meta.resolve.root);
const list = [...seen].map(id => pkgs.get(id)).sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));

if (mode === '--summary') {
  const by = new Map();
  for (const p of list) {
    const l = p.license || (p.license_file ? `(file) ${p.license_file}` : 'UNKNOWN');
    by.set(l, (by.get(l) || []).concat(`${p.name} ${p.version}`));
  }
  for (const [l, names] of [...by].sort((a, b) => b[1].length - a[1].length)) {
    console.log(`${names.length.toString().padStart(4)}  ${l}${names.length <= 6 ? '   ← ' + names.join(', ') : ''}`);
  }
  console.log(`合計 ${list.length} 個`);
  process.exit(0);
}

// ライセンスの本文: クレートに入っている LICENSE* / COPYING* / NOTICE* を全部写す
const text = [];
text.push('かんたん音声配信ソフト (EasyAudioStreamer.exe) に含まれる第三者のソフトウェア');
text.push('Third-party software included in EasyAudioStreamer.exe');
text.push('');
text.push(`Rust のクレート ${list.length} 個。それぞれの名前・版・ライセンス・ソースの場所と、クレートに入っているライセンスの文書を、そのまま載せる。`);
text.push('ffmpeg.exe は別のプログラムとして同梱している (ffmpeg\\LICENSE・ffmpeg\\README.txt)。');
text.push('');
const missing = [];
// クレートに本文が無いときに使う標準の本文 (ほかのクレートの LICENSE-APACHE / MIT の型)
const findText = re => {
  for (const q of list) {
    const dir = path.dirname(q.manifest_path);
    const f = fs.readdirSync(dir).find(f => re.test(f));
    if (f) return fs.readFileSync(path.join(dir, f), 'utf8').replace(/\r\n/g, '\n').trimEnd();
  }
  return null;
};
const apacheText = findText(/^LICENSE-APACHE$/i);
const mitText = authors => [
  'MIT License',
  '',
  `Copyright (c) ${authors && authors.length ? authors.join(', ') : 'the authors'}`,
  '',
  'Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:',
  '',
  'The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.',
  '',
  'THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.',
].join('\n');
for (const p of list) {
  const dir = path.dirname(p.manifest_path);
  const files = fs.readdirSync(dir).filter(f => /^(LICEN[CS]E|COPYING|NOTICE|UNLICENSE|COPYRIGHT)/i.test(f) && fs.statSync(path.join(dir, f)).isFile()).sort();
  text.push('='.repeat(80));
  text.push(`${p.name} ${p.version}`);
  text.push(`License: ${p.license || p.license_file || 'UNKNOWN'}`);
  if (p.repository) text.push(`Source: ${p.repository}`);
  text.push('='.repeat(80));
  if (!files.length) {
    missing.push(`${p.name} ${p.version} (${p.license})`);
    const lic = p.license || '';
    text.push('(クレートにライセンスの文書が入っていないので、宣言されたライセンスの標準の本文を載せる)');
    if (/MIT/.test(lic)) {
      text.push('--- MIT ---');
      text.push(mitText(p.authors));
      text.push('');
    }
    if (/Apache-2\.0/.test(lic) && apacheText) {
      text.push('--- Apache-2.0 ---');
      text.push(apacheText);
      text.push('');
    }
  }
  for (const f of files) {
    text.push(`--- ${f} ---`);
    text.push(fs.readFileSync(path.join(dir, f), 'utf8').replace(/\r\n/g, '\n').trimEnd());
    text.push('');
  }
  text.push('');
}
fs.writeFileSync(out, text.join('\r\n'));
console.log(`${list.length} 個を ${out} に書いた`);
if (missing.length) console.log(`ライセンスの文書がクレートに無いので標準の本文を載せたもの ${missing.length} 個:\n  ` + missing.join('\n  '));
