// Which game server a `?server=` link may point the game at (kept apart from online.ts so Node can test it).

const LOCAL = ['localhost', '127.0.0.1', '[::1]'];
/// `?server=` is honoured only for a server on this computer, or when the game itself runs locally: the game sends
/// the player's account key to its server, so a shared link must not be able to point it somewhere else.
export function testServer(asked: string | null, pageHost: string): string {
  if (!asked) return '';
  try {
    const u = new URL(asked);
    if (u.protocol !== 'http:' && u.protocol !== 'https:' && u.protocol !== 'ws:' && u.protocol !== 'wss:') return '';
    return LOCAL.includes(u.hostname) || LOCAL.includes(pageHost) ? asked : '';
  } catch {
    return '';
  }
}
