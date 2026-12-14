// Remove the disposable profile only after Chromium has shut down.
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'sharmanka-smoke-'));
try {
  const result = spawnSync(require('electron'), [path.join(__dirname, 'smoke.cjs'), ...process.argv.slice(2)], {
    stdio: 'inherit',
    windowsHide: true,
    env: { ...process.env, SHARMANKA_TEST_PROFILE: dir }
  });
  if (fs.existsSync(path.join(dir,'result.json'))) console.log(fs.readFileSync(path.join(dir,'result.json'),'utf8'));
  if (result.error) throw result.error;
  process.exitCode = result.status ?? 1;
  if (!process.exitCode && !fs.existsSync(path.join(dir, 'checks-passed'))) process.exitCode = 1;
} finally {
  fs.rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}