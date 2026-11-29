const { execFileSync } = require('node:child_process');

module.exports = ({ appOutDir, electronPlatformName }) => {
  if (electronPlatformName !== 'win32') return;

  const evs = ['-m', 'castlabs_evs.vmp', '--no-ask'];
  execFileSync('python', [...evs, 'sign-pkg', appOutDir], { stdio: 'inherit' });
  execFileSync('python', [...evs, 'verify-pkg', appOutDir], { stdio: 'inherit' });
};
