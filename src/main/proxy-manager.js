const { app } = require('electron');
const native = require('./native');

// HTTP authentication belongs to the requesting Chromium session.
const sessions = new WeakMap();
app.on('login', (event, contents, _request, info, callback) => {
  if (!info.isProxy || !contents) return;
  const entry = sessions.get(contents.session);
  if (!entry || entry.host !== info.host.toLowerCase() || entry.port !== Number(info.port)) return;
  event.preventDefault();
  callback(entry.username, entry.password);
});

async function applySessionProxy(session, config = {}, service) {
  const rules = await native.call('proxyRules', [service, config]);
  sessions.delete(session);
  if (config.enabled && config.username && /^https?$/.test(config.type)) {
    const proxy = new URL(rules);
    sessions.set(session, {
      host: proxy.hostname, port: Number(proxy.port || 80),
      username: config.username, password: config.password || ''
    });
  }
  await session.setProxy(rules
    ? { proxyRules: rules, proxyBypassRules: '<local>;localhost;127.0.0.1' }
    : { mode: 'direct' });
  await Promise.allSettled([session.clearAuthCache(), session.closeAllConnections(), session.clearHostResolverCache()]);
}

module.exports = { applySessionProxy, testProxy: cfg => native.call('testProxy', [cfg]) };