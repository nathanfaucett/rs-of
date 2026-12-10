import init, { WebServer } from '/pkg/iroh_chain_wasm.js';

export async function probe({ relay, seed, browser, control, chain }) {
  const deadline = (promise, stage) => {
    let timer;
    return Promise.race([
      promise,
      new Promise((_, reject) => {
        timer = setTimeout(() => reject(new Error(`${stage}: deadline exceeded`)), 15000);
      }),
    ]).finally(() => clearTimeout(timer));
  };
  await init();
  const endpoint = await deadline(WebServer.create(seed, [relay]), 'bind');
  try {
    if (endpoint.endpoint_id() !== browser) throw new Error('unexpected browser identity');
    endpoint.add_peer(control);
    const stream = await deadline((async () => {
      for (let attempt = 0; ; ++attempt) {
        try { return await endpoint.open_stream(control); } catch (error) {
          if (error.message !== 'No addressing information available' || attempt === 40) throw error;
          await new Promise(ok => setTimeout(ok, 100));
        }
      }
    })(), 'relay control connect');
    try {
      await deadline(stream.write(new Uint8Array([1, 4, 9])), 'relay control write');
      stream.finish();
      const reply = await deadline(stream.read_to_end(16), 'relay control read');
      if (String(reply) !== '2,5,10') throw new Error(`unexpected control response: ${reply}`);
      console.log('PASS: native data/1 relay control returned 2,5,10');
    } finally {
      stream.free();
    }
    endpoint.add_peer(chain);
    try {
      const sql = await deadline(endpoint.open_stream(chain), 'Chain SQL connect');
      sql.free();
    } catch (error) {
      if (!error.message.includes("error 120: peer doesn't support any known protocol")) throw error;
      return error.message;
    }
    throw new Error('Inconclusive: generic stream opened without proving Chain admission or SQL exchange');
  } finally {
    await deadline(endpoint.close(), 'close');
    endpoint.free();
  }
}
