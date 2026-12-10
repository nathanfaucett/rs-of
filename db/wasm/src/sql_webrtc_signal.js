export async function exchangeSignal(challenge, body) {
  const path = challenge ? '/chain-rendezvous/v1' : '/chain-rendezvous/webrtc/v1';
  if (body.length > 64 * 1024) throw new Error('oversized rendezvous request');
  const response = await fetch(path, {
    method: 'POST', body, mode: 'same-origin', credentials: 'omit',
    redirect: 'error', cache: 'no-store', signal: AbortSignal.timeout(5000),
  });
  if (!response.ok) {
    await response.body?.cancel();
    throw new Error(`Chain rendezvous rejected request (${response.status})`);
  }
  if (response.status === 204) return '';
  const reader = response.body.getReader();
  const decoder = new TextDecoder('utf-8', { fatal: true });
  let length = 0;
  let json = '';
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) return json + decoder.decode();
      length += value.length;
      if (length > 64 * 1024) throw new Error('oversized rendezvous response');
      json += decoder.decode(value, { stream: true });
    }
  } finally { await reader.cancel(); }
}
