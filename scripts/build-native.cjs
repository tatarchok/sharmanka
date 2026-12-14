const fs = require('node:fs');
const path = require('node:path');
const { execFileSync } = require('node:child_process');

const root = path.resolve(__dirname, '..');
process.chdir(root);
const run = (bin, args) => execFileSync(bin, args, { stdio: 'inherit' });
const platform = { win32: 'sharmanka_core.dll', darwin: 'libsharmanka_core.dylib', linux: 'libsharmanka_core.so' };
function update(file, bytes) {
  if (fs.existsSync(file) && fs.readFileSync(file).equals(bytes)) return;
  fs.writeFileSync(file + '.new', bytes);
  fs.renameSync(file + '.new', file);
}

run('cargo', ['build', '--locked', '--release', '--target-dir', 'target']);
run('rustc', ['native/renderer.rs', '--edition=2024', '--target', 'wasm32-unknown-unknown',
  '--crate-type=cdylib', '-Copt-level=s', '-Cstrip=symbols', '-Cpanic=abort', '-o', 'target/player.wasm']);
const wasm = fs.readFileSync('target/player.wasm');
if (!WebAssembly.validate(wasm)) throw new Error('Invalid player module');
update('native/sharmanka.node', fs.readFileSync(path.join('target/release', platform[process.platform])));
const source = "const playerCore = new WebAssembly.Instance(new WebAssembly.Module(Uint8Array.fromBase64('" +
  wasm.toString('base64') + "'))).exports;\n";
update('src/renderer/js/player-core.js', Buffer.from(source));