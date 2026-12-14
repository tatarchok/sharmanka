const { execFileSync } = require('node:child_process');
const path = require('node:path');
const fs = require('node:fs');

module.exports = ({ appOutDir, electronPlatformName }) => {
  if (electronPlatformName !== 'win32') return;

  const python = process.env.EVS_PYTHON || 'python';
  const evs = ['-m', 'castlabs_evs.vmp', '--no-ask'];
  execFileSync(python, [...evs, 'sign-pkg', appOutDir], { stdio: 'inherit' });
  execFileSync(python, [...evs, 'verify-pkg', appOutDir], { stdio: 'inherit' });
  if (!fs.existsSync(path.join(appOutDir, 'Sharmanka.exe.sig'))) {
    throw new Error('В сборке отсутствует подпись Sharmanka.exe.sig для Spotify');
  }
};
