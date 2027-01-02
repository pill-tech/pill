// A server the bridge reaches over Streamable HTTP (its config's `url`): no
// process is started; the headers and the session go with every request;
// answers come as an event stream or as JSON; calls run side by side; a
// notice refreshes the catalog; a stream of notices that drops fails no call
// and is opened again, later each time, the catalog fetched once more for what
// changed meanwhile, and one refused (503) is asked for again the same way,
// but never where there is none (405); a cancel is said and its call let go; a
// session the server lost is opened again and the refused call, never run,
// sent once more; one cut short is never sent again; shutdown ends the
// session.
import assert from 'node:assert/strict';
import {createServer} from 'node:http';
import {randomUUID} from 'node:crypto';

const {default: extension} = await import(process.argv[2]);
const KEY = 'Bearer fixture-key';
const sessions = new Map();
const seen = [], ran = [], waiting = new Map();
let json = false, extra = 0, listed, drop;

const server = createServer(async (request, response) => {
  const chunks = [];
  for await (const chunk of request) chunks.push(chunk);
  const id = request.headers['mcp-session-id'];
  const message = chunks.length ? JSON.parse(Buffer.concat(chunks)) : undefined;
  seen.push({method: request.method, rpc: message?.method, id, key: request.headers.authorization, at: Date.now()});
  const refuse = status => { response.writeHead(status); response.end(); };
  if (request.headers.authorization !== KEY) return refuse(401);
  if (message?.method === 'initialize') {
    const opened = randomUUID();
    sessions.set(opened, {});
    response.setHeader('Mcp-Session-Id', opened);
    return answer({protocolVersion: '2024-11-05', capabilities: {tools: {}}, serverInfo: {name: 'http', version: '1'}});
  }
  if (!id) return refuse(400);
  const session = sessions.get(id);
  if (!session) return refuse(404);
  if (request.method === 'DELETE') { sessions.delete(id); return refuse(200); }
  if (request.method === 'GET') {
    const how = drop;
    drop = undefined;
    // Reset before any answer, or answered and closed at once.
    if (how === 'reset') return request.socket.resetAndDestroy();
    if (typeof how === 'number') return refuse(how);
    response.writeHead(200, {'Content-Type': 'text/event-stream'});
    response.write(': open\n\n');
    if (how === 'close') return response.end();
    session.notices = response;
    return;
  }
  if (message.method === 'notifications/cancelled') waiting.get('hold')?.();
  if (message.id === undefined) return refuse(202);
  if (message.method === 'tools/list') {
    const tools = ['echo', 'hold', 'cut', ...Array.from({length: extra}, (_, i) => `extra_${i}`)];
    listed = tools;
    return answer({tools: tools.map(name => ({name, description: name, inputSchema: {type: 'object'}}))});
  }
  const {name, arguments: args} = message.params;
  ran.push(name);
  if (name === 'cut') { response.writeHead(200, {'Content-Type': 'text/event-stream'}); response.write(': still working\n\n'); return setTimeout(() => response.destroy(), 20); }
  if (name === 'hold') {
    response.writeHead(200, {'Content-Type': 'text/event-stream'});
    response.write(': still working\n\n');
    response.on('close', () => waiting.set('closed', true));
    waiting.set('answer', () => response.end(`data: ${JSON.stringify({jsonrpc: '2.0', id: message.id, result: {content: [{type: 'text', text: 'held'}]}})}\n\n`));
    return waiting.set('hold', () => response.end());
  }
  answer({content: [{type: 'text', text: args.text}], structuredContent: {session: id}});

  function answer(result) {
    const body = JSON.stringify({jsonrpc: '2.0', id: message.id, result}, null, json ? 2 : 0);
    if (json) { response.setHeader('Content-Type', 'application/json'); return response.end(body); }
    response.setHeader('Content-Type', 'text/event-stream');
    // Cut in the middle, a character's bytes included.
    const bytes = Buffer.from(`: still working\n\nevent: message\ndata: ${body}\n\n`);
    response.write(bytes.subarray(0, bytes.length - 9));
    setTimeout(() => response.end(bytes.subarray(bytes.length - 9)), 5);
  }
});
await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
const url = `http://127.0.0.1:${server.address().port}/mcp`;

const load = headers => {
  process.env.ZERON_PI_MCP = JSON.stringify({name: 'pill', command: '', args: [], env: {ZERON_MARK: '1'}, url, headers});
  const handlers = {}, tools = {};
  extension({on: (event, fn) => handlers[event] = fn, registerTool: tool => tools[tool.name] = tool});
  return {handlers, tools};
};
const until = async (check, what) => {
  const began = Date.now();
  while (!check()) {
    if (Date.now() - began > 5000) assert.fail(`waited 5 s for ${what}`);
    await new Promise(resolve => setTimeout(resolve, 5));
  }
};
const text = result => result.content[0].text;

try {
  for (json of [false, true]) {
    seen.length = ran.length = 0;
    extra = 0;
    waiting.clear();
    const {handlers, tools} = load({Authorization: KEY});
    await handlers.session_start();
    const echo = (text, signal) => tools.pill_echo.execute('c', {text}, signal);
    assert.deepEqual(Object.keys(tools).sort(), ['pill_cut', 'pill_echo', 'pill_hold']);

    // Side by side, each its own answer, in one session. A line separator
    // and a multi-byte character arrive whole.
    const said = ['a\u2028b', 'é🎈', 'c'];
    const got = await Promise.all(said.map(one => echo(one)));
    assert.deepEqual(got.map(text), said);
    assert.equal(new Set(got.map(one => one.details.session)).size, 1);
    const first = got[0].details.session;

    // Every request shows the key; every one but the opening, its session.
    await until(() => seen.some(one => one.method === 'GET'), 'the stream of notices');
    assert.ok(seen.every(one => one.key === KEY));
    assert.ok(seen.every(one => (one.rpc === 'initialize') === (one.id === undefined)), JSON.stringify(seen));

    // A notice on the session's own stream refreshes the catalog.
    await until(() => sessions.get(first).notices, 'the notices');
    const lists = () => seen.filter(one => one.rpc === 'tools/list').length;
    const before = lists();
    sessions.get(first).notices.write('data: {"jsonrpc":"2.0","method":"notifications/tools/list_changed"}\n\n');
    await until(() => lists() === before + 1, 'the refreshed catalog');

    // The stream of notices is reset while a call is in flight on its own
    // connection, and the next one drops at once: the call is not failed, the
    // stream is opened again in the same session, later the second time, and
    // the call's answer arrives.
    const gets = () => seen.filter(one => one.method === 'GET');
    const streams = gets().length;
    ran.length = 0;
    let settled = false;
    const inFlight = tools.pill_hold.execute('c', {});
    inFlight.then(() => settled = true, () => settled = true);
    await until(() => waiting.has('answer'), 'the call in flight');
    const {notices} = sessions.get(first);
    assert.equal(lists(), before + 1, 'the first stream fetches nothing more');
    drop = json ? 'close' : 'reset';
    notices.socket.resetAndDestroy();
    // A tool comes while no stream is open: no notice of it is ever sent.
    extra = 1;
    await until(() => sessions.get(first)?.notices !== notices, 'the stream of notices again');
    const [second, third] = gets().slice(streams);
    assert.equal(gets().length, streams + 2);
    assert.ok(third.at - second.at >= 1900, `asked again after ${third.at - second.at} ms`);
    assert.ok(gets().every(one => one.id === first));
    assert.equal(settled, false, 'the call outlives the stream');
    waiting.get('answer')();
    assert.equal(text(await inFlight), 'held');
    assert.deepEqual(ran, ['hold']);
    assert.equal(seen.filter(one => one.rpc === 'initialize').length, 1);
    // The bridge is told of it all the same: one list for each stream opened
    // after the drop (the one closed at once was open too, the one reset
    // never was).
    const relisted = before + 1 + (json ? 2 : 1);
    await until(() => lists() === relisted, 'the catalog after the drop');
    assert.ok(listed.includes('extra_0'), 'the tool that came meanwhile');
    sessions.get(first).notices.write('data: {"jsonrpc":"2.0","method":"notifications/tools/list_changed"}\n\n');
    await until(() => lists() === relisted + 1, 'a notice on the new stream');
    extra = 0;
    waiting.clear();

    // A cancel is said to the server, and its call is let go.
    const stop = new AbortController();
    const held = tools.pill_hold.execute('c', {}, stop.signal);
    await until(() => waiting.has('hold'), 'the held call');
    stop.abort();
    await assert.rejects(held, /cancelled/);
    await until(() => waiting.has('closed') && seen.some(one => one.rpc === 'notifications/cancelled'), 'the cancel');
    assert.equal(text(await echo('after a cancel')), 'after a cancel');

    // The server lost the session: one new handshake, and the call it
    // refused, which never ran, runs once.
    sessions.clear();
    ran.length = 0;
    const again = await echo('again');
    assert.equal(text(again), 'again');
    assert.notEqual(again.details.session, first);
    assert.deepEqual(ran, ['echo']);

    // Cut short: it may have run, so it is said failed, never sent again;
    // the next call opens a new session.
    ran.length = 0;
    await assert.rejects(tools.pill_cut.execute('c', {}), /closed the connection/);
    const next = await echo('next');
    assert.equal(text(next), 'next');
    assert.deepEqual(ran, ['cut', 'echo']);

    // Shutdown ends the session at the server.
    handlers.session_shutdown();
    await until(() => !sessions.has(next.details.session), 'the DELETE');
  }

  // The stream of notices is refused as the session starts: asked for again
  // after a 503, and the catalog fetched once more as it opens; a 405 says
  // there is none, and it is never asked for again.
  for (const status of [503, 405]) {
    seen.length = 0;
    extra = 0;
    drop = status;
    const {handlers, tools} = load({Authorization: KEY});
    await handlers.session_start();
    const gets = () => seen.filter(one => one.method === 'GET');
    const lists = () => seen.filter(one => one.rpc === 'tools/list').length;
    await until(() => gets().length === 1, `the GET answered ${status}`);
    const before = lists();
    extra = 1;
    if (status === 503) {
      await until(() => lists() === before + 1, 'the catalog after the 503');
      assert.equal(gets().length, 2);
      assert.ok(gets()[1].at - gets()[0].at >= 900, `asked again after ${gets()[1].at - gets()[0].at} ms`);
      assert.equal(gets()[1].id, gets()[0].id, 'in the same session');
      assert.ok(listed.includes('extra_0'), 'the tool that came meanwhile');
    } else {
      // Past the first wait (1 s) before another would be asked for.
      await new Promise(resolve => setTimeout(resolve, 1500));
      assert.equal(gets().length, 1, 'never asked again');
      assert.equal(lists(), before);
    }
    assert.equal(text(await tools.pill_echo.execute('c', {text: 'still'})), 'still');
    assert.equal(seen.filter(one => one.rpc === 'initialize').length, 1);
    handlers.session_shutdown();
  }

  // A key the server refuses: the session starts with the meta-tools, and
  // a call says why, as for a command that does not start.
  const wrong = load({Authorization: 'Bearer wrong'});
  const write = process.stderr.write;
  let stderr = '';
  process.stderr.write = chunk => { stderr += chunk; return true; };
  try { await wrong.handlers.session_start(); } finally { process.stderr.write = write; }
  assert.match(stderr, /HTTP 401/);
  assert.ok(!stderr.includes('Bearer'), 'the key is never said');
  await assert.rejects(wrong.tools.pill_call_tool.execute('c', {name: 'echo'}), /could not be reached after 3 attempts \(the MCP server answered HTTP 401\)/);
  wrong.handlers.session_shutdown();
} finally {
  server.closeAllConnections();
  server.close();
}
