// Remote music storage over WebDAV (HTTP).
// Lets the library use a folder like http://192.168.0.14:8080/music exactly like a local folder:
// list files, read tags (via HTTP Range), stream for playback, upload downloads, delete files/albums.
const { safeStorage } = require('electron');

function isRemotePath(p) {
  return typeof p === 'string' && /^https?:\/\//i.test(p.trim());
}

function safeDecode(s) {
  try { return decodeURIComponent(s); } catch (e) { return s; }
}

// One canonical form for every remote URL (servers differ in how they percent-encode hrefs)
function canonicalUrl(input, { dir = false } = {}) {
  const u = new URL(input);
  const segments = u.pathname.split('/').map(seg => encodeURIComponent(safeDecode(seg)));
  let pathname = segments.join('/').replace(/\/+/g, '/');
  if (pathname.length > 1 && pathname.endsWith('/')) pathname = pathname.slice(0, -1);
  if (dir && !pathname.endsWith('/')) pathname += '/';
  return `${u.protocol}//${u.host}${pathname || '/'}`;
}

const urlPath = {
  dirname(url) {
    const u = new URL(url);
    u.pathname = u.pathname.slice(0, u.pathname.lastIndexOf('/') + 1);
    return canonicalUrl(u);
  }
};

// Only Electron has access to safeStorage and the playback session.
class RemoteStorage {
  constructor() {
    this.rootUrl = '';
    this.username = '';
    this.password = '';
  }

  // ---- configuration -------------------------------------------------------
  configure(remoteCfg) {
    const cfg = remoteCfg || {};
    this.rootUrl = cfg.url ? canonicalUrl(cfg.url) : '';
    this.username = cfg.username || '';
    this.password = RemoteStorage.decryptPassword(cfg.password);
  }

  static encryptPassword(plain) {
    if (!plain) return '';
    try {
      if (safeStorage.isEncryptionAvailable()) {
        return 'enc:' + safeStorage.encryptString(plain).toString('base64');
      }
    } catch (e) {}
    return 'plain:' + Buffer.from(plain, 'utf8').toString('base64');
  }

  static decryptPassword(stored) {
    if (!stored) return '';
    try {
      if (stored.startsWith('enc:')) return safeStorage.decryptString(Buffer.from(stored.slice(4), 'base64'));
      if (stored.startsWith('plain:')) return Buffer.from(stored.slice(6), 'base64').toString('utf8');
    } catch (e) {}
    return '';
  }

  isConfigured() {
    return !!this.rootUrl;
  }

  get origin() {
    try { return this.rootUrl ? new URL(this.rootUrl).origin : ''; } catch (e) { return ''; }
  }

  credentials() {
    return { url: this.rootUrl, username: this.username, password: this.password };
  }

  contains(url) {
    if (!this.rootUrl || !isRemotePath(url)) return false;
    try {
      const file = canonicalUrl(url);
      return file === this.rootUrl || file.startsWith(this.rootUrl.replace(/\/$/, '') + '/');
    } catch { return false; }
  }

  authHeaderFor(url) {
    if (!this.username || !this.contains(url)) return null;
    return 'Basic ' + Buffer.from(this.username + ':' + this.password).toString('base64');
  }
}

const remoteStorage = new RemoteStorage();

module.exports = { remoteStorage, RemoteStorage, isRemotePath, canonicalUrl, urlPath };
