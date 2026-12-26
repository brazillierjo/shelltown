#!/usr/bin/env node
import { userInfo } from 'node:os';
// Checks the protocol without dependencies. Exit code 0 if everything passes.
//   - every example is valid JSON, fits on one NDJSON line, and complies with the schema;
//   - every message of the model has its example, and every example has its message;
//   - the cases in tests/invalid are refused;
//   - no decision on the client channel, no absolute path to a client, no personal trace;
//   - the example fingerprints are correct; everything generated is up to date.
import { readFileSync, readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import * as M from './model.mjs';
import * as X from './examples.mjs';
import { buildDts, buildExamples, buildFlow, buildSchema, fillDoc, pretty } from './build.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const failures = [];
const fail = (msg) => failures.push(msg);
let checks = 0;

// --- Minimal JSON Schema validator (what build.mjs produces) ------------------------------------
const schema = JSON.parse(readFileSync(join(HERE, 'schema/protocol.schema.json'), 'utf8'));
const typeOf = (v) => (v === null ? 'null' : Array.isArray(v) ? 'array' : typeof v);
function validate(v, s, path = '$', errors = []) {
  if (s.$ref) {
    const name = s.$ref.replace('#/$defs/', '');
    if (!schema.$defs[name]) throw new Error(`unknown reference: ${name}`);
    return validate(v, schema.$defs[name], path, errors);
  }
  if (s.anyOf) {
    const results = s.anyOf.map((sub) => validate(v, sub, path, []));
    if (!results.some((r) => r.length === 0)) {
      const best = results.reduce((a, b) => (a.length <= b.length ? a : b));
      errors.push(...best);
    }
    return errors;
  }
  if (s.const !== undefined && v !== s.const) errors.push(`${path} : expected ${JSON.stringify(s.const)}`);
  if (s.enum && !s.enum.includes(v)) errors.push(`${path} : value ${JSON.stringify(v)} not in ${s.enum.join(', ')}`);
  if (s.type) {
    const t = typeOf(v);
    const ok = s.type === t || (s.type === 'integer' && t === 'number' && Number.isInteger(v));
    if (!ok) {
      errors.push(`${path} : type ${t}, expected ${s.type}`);
      return errors;
    }
  }
  if (typeof v === 'string') {
    if (s.pattern && !new RegExp(s.pattern, 'u').test(v)) errors.push(`${path} : does not match ${s.pattern}`);
    if (s.minLength !== undefined && [...v].length < s.minLength) errors.push(`${path} : too short`);
    if (s.maxLength !== undefined && [...v].length > s.maxLength) errors.push(`${path} : too long`);
  }
  if (typeof v === 'number') {
    if (s.minimum !== undefined && v < s.minimum) errors.push(`${path} : below ${s.minimum}`);
    if (s.maximum !== undefined && v > s.maximum) errors.push(`${path} : above ${s.maximum}`);
  }
  if (Array.isArray(v) && s.items) v.forEach((x, i) => validate(x, s.items, `${path}[${i}]`, errors));
  if (typeOf(v) === 'object' && (s.properties || s.additionalProperties !== undefined)) {
    for (const r of s.required ?? []) if (!(r in v)) errors.push(`${path}.${r} : missing`);
    for (const [k, x] of Object.entries(v)) {
      if (s.properties && k in s.properties) validate(x, s.properties[k], `${path}.${k}`, errors);
      else if (s.additionalProperties === false) errors.push(`${path}.${k} : unexpected field`);
      else if (s.additionalProperties && typeof s.additionalProperties === 'object') validate(x, s.additionalProperties, `${path}.${k}`, errors);
    }
  }
  return errors;
}

// --- Examples -----------------------------------------------------------------------------------
const EX_DIR = join(HERE, 'examples');
const names = readdirSync(EX_DIR).filter((f) => f.endsWith('.json')).map((f) => f.replace(/\.json$/, ''));
const frames = {};
for (const name of names) {
  const raw = readFileSync(join(EX_DIR, `${name}.json`), 'utf8');
  checks += 1;
  if (raw.charCodeAt(0) === 0xfeff) fail(`${name} : BOM mark`);
  let frame;
  try { frame = JSON.parse(raw); } catch (e) { fail(`${name} : invalid JSON: ${e.message}`); continue; }
  frames[name] = frame;
  const line = JSON.stringify(frame);
  if (/[\n\r]/.test(line)) fail(`${name} : the frame does not fit on one line`);
  if (Buffer.byteLength(line) > 8388608) fail(`${name} : more than 8 MiB`);
}

// Which definition to apply to each file.
function defFor(name) {
  if (name.startsWith('client.req.')) return `Req.${name.slice('client.req.'.length)}`;
  if (name.startsWith('client.res.error.')) return 'Res.error';
  if (name.startsWith('client.res.')) return `Res.${name.slice('client.res.'.length)}`;
  if (name.startsWith('client.evt.')) return `Evt.${name.slice('client.evt.'.length)}`;
  if (name.startsWith('client.str.')) return `Str.${name.slice('client.str.'.length)}`;
  const f = frames[name];
  return f ? `Frame.${f.type}` : null;
}
for (const name of names) {
  const f = frames[name];
  if (!f) continue;
  const def = defFor(name);
  checks += 1;
  if (!schema.$defs[def]) { fail(`${name} : no definition ${def}`); continue; }
  const errors = validate(f, { $ref: `#/$defs/${def}` });
  if (errors.length) fail(`${name} : ${errors.slice(0, 5).join(' ; ')}`);
  // The schema root must accept it too.
  if (validate(f, { anyOf: schema.anyOf }).length) fail(`${name} : refused by the schema root`);
}

// Coverage: one example per message, and no orphan example.
const expected = new Set();
for (const m of Object.keys(M.requests)) { expected.add(`client.req.${m}`); expected.add(`client.res.${m}`); }
for (const e of Object.keys(M.events)) expected.add(`client.evt.${e}`);
for (const s of Object.keys(M.streams)) expected.add(`client.str.${s}`);
for (const k of Object.keys(M.clientFrames)) expected.add(`client.${k}`);
for (const k of Object.keys(M.decisionFrames)) expected.add(k.startsWith('decision.') ? k : `decision.${k}`);
for (const k of Object.keys(M.hookFrames)) expected.add(k);
for (const k of Object.keys(M.mcpFrames)) expected.add(k);
for (const e of expected) { checks += 1; if (!(e in frames)) fail(`missing example: ${e}`); }
const allowedExtra = /^(client\.res\.error\.|client\.hello-reprise$|client\.welcome-reprise$)/;
for (const n of names) if (!expected.has(n) && !allowedExtra.test(n)) fail(`example without a message: ${n}`);

// List required by the brief: these messages must exist.
for (const m of ['session.send', 'session.stop', 'session.resume', 'session.archive', 'session.create', 'session.outbox', 'session.retrySend', 'session.discardSend', 'transcript.page', 'search', 'terminal.subscribe', 'terminal.unsubscribe', 'terminal.input', 'terminal.resize', 'room.rename', 'room.setTheme', 'settings.get', 'settings.set']) {
  checks += 1;
  if (!M.requests[m]) fail(`expected request missing: ${m}`);
}

// --- Refused cases --------------------------------------------------------------------------------
const INV = join(HERE, 'tests/invalid');
const roots = { client: 'ClientChannelFrame', decision: 'DecisionChannelFrame', hook: 'HookChannelFrame', mcp: 'McpChannelFrame' };
for (const f of readdirSync(INV)) {
  const family = f.split('.')[0];
  const frame = JSON.parse(readFileSync(join(INV, f), 'utf8'));
  checks += 1;
  if (validate(frame, { $ref: `#/$defs/${roots[family]}` }).length === 0) fail(`tests/invalid/${f} : accepted wrongly`);
}

// --- Security rules -------------------------------------------------------------------------
// sec_protocol_no_decide_verb_on_client_channel.
const DECISION_WORDS = /(decide|decision|approve|deny|allow|grant|behavior|verdict)/i;
for (const m of Object.keys(M.requests)) { checks += 1; if (DECISION_WORDS.test(m)) fail(`suspicious client method: ${m}`); }
for (const e of Object.keys(M.events)) { checks += 1; if (/decision|verdict/i.test(e)) fail(`suspicious client event: ${e}`); }
for (const key of ['behavior', 'updatedInput', 'updatedPermissions', 'fingerprint']) {
  for (const [m, s] of Object.entries(M.requests)) {
    checks += 1;
    if (JSON.stringify(Object.keys(s.params ?? {})).includes(key)) fail(`${m} : forbidden parameter ${key}`);
  }
}
checks += 1;
const submit = M.decisionFrames['decision.submit'].fields;
if (Object.keys(submit).sort().join() !== 'behavior,evidence,fingerprint,permissionId') fail('decision.submit : unexpected fields');
checks += 1;
if (M.hookFrames['hook.verdict'].fields.decision[0].values.join() !== 'allow,deny,none') fail('hook.verdict : unexpected values');
// Hook fingerprint chain: the challenge and H come back identical.
checks += 2;
const hp = frames['hook.permission'];
for (const key of ['hook.ack', 'hook.verdict']) {
  if (frames[key].challenge !== hp.challenge || frames[key].inputSha256 !== hp.inputSha256) fail(`${key} : challenge or H differ from hook.permission`);
}

// sec_protocol_actor_field_present: every event of the client channel can say who caused it.
for (const e of Object.keys(M.events)) {
  checks += 1;
  if (!schema.$defs[`Evt.${e}`].properties.actor) fail(`${e} : no actor field`);
}

// No absolute path, pid, socket, nor decision field towards a client.
const ABS = /(^|[\s"'(=])(\/Users\/|\/home\/|\/private\/|\/tmp\/|\/var\/|\/etc\/|~\/|[A-Z]:\\)/;
const FORBIDDEN_KEYS = new Set(['pid', 'cwd', 'transcriptPath', 'transcript_path', 'socket', 'messagingSocketPath', 'behavior', 'updatedInput', 'updatedPermissions', 'fingerprint', 'token', 'email']);
function walk(v, visit, path = '$') {
  if (Array.isArray(v)) v.forEach((x, i) => walk(x, visit, `${path}[${i}]`));
  else if (v && typeof v === 'object') for (const [k, x] of Object.entries(v)) { visit(k, x, `${path}.${k}`); walk(x, visit, `${path}.${k}`); }
}
for (const [name, frame] of Object.entries(frames)) {
  if (!name.startsWith('client.')) continue;
  walk(frame, (k, x, p) => {
    checks += 1;
    if (FORBIDDEN_KEYS.has(k) && !(name === 'client.hello-reprise' && p === '$.auth.token')) fail(`${name} : forbidden key ${p}`);
    if (typeof x === 'string' && ABS.test(x)) fail(`${name} : absolute path at ${p}`);
  });
}

// Capability rule: refusal = readable reason and no mode.
for (const [name, frame] of Object.entries(frames)) {
  walk(frame, (k, x, p) => {
    if (!x || typeof x !== 'object' || !('allowed' in x) || !('modes' in x)) return;
    checks += 1;
    if (x.allowed === false && (x.modes.length !== 0 || !x.reason)) fail(`${name} : capability refused without a reason at ${p}`);
    if (x.allowed === true && x.modes.length === 0) fail(`${name} : capability granted without a mode at ${p}`);
  });
}

// A state `unknown` or `error` always says why, and only the demo simulates.
for (const [name, frame] of Object.entries(frames)) {
  const sessions = [];
  walk(frame, (k, x) => { if (x && typeof x === 'object' && 'appearanceSeed' in x && 'stateSource' in x) sessions.push(x); });
  for (const s of sessions) {
    checks += 1;
    if ((s.state === 'unknown' || s.state === 'error') && !s.stateReason) fail(`${name} : ${s.id} in ${s.state} without a reason`);
    if (s.source === 'demo' && s.stateSource !== 'simulation') fail(`${name} : demo session without simulation`);
    if (s.source !== 'demo' && s.stateSource === 'simulation') fail(`${name} : simulation outside demo mode`);
  }
}

// `message.upserted`: seq and rev match.
checks += 1;
const mu = frames['client.evt.message.upserted'];
if (mu && mu.seq !== mu.data.message.rev) fail('message.upserted : seq differs from message.rev');

// Example fingerprints: test vectors for Rust and Swift.
checks += 2;
const req = frames['decision.request'].request;
if (req.fingerprint.value !== X.fingerprint(X.fingerprintInputForPermission(req)).value) fail('decision.request : wrong fingerprint');
const ges = frames['decision.gesture.request'].gesture;
if (ges.fingerprint.value !== X.fingerprint(X.fingerprintInputForGesture(ges)).value) fail('gesture.request : wrong fingerprint');

// No personal trace in this folder.
const PERSONAL = new RegExp(`/Users/${userInfo().username}/|Documents/Development`);
for (const f of ['PROTOCOL.md', 'model.mjs', 'examples.mjs', 'protocol.d.ts', 'schema/protocol.schema.json']) {
  checks += 1;
  if (PERSONAL.test(readFileSync(join(HERE, f), 'utf8'))) fail(`${f} : personal trace`);
}
for (const n of names) { checks += 1; if (PERSONAL.test(JSON.stringify(frames[n]))) fail(`${n} : personal trace`); }

// --- Everything generated is up to date ------------------------------------------------------------------
const fresh = buildExamples();
for (const [name, frame] of Object.entries(fresh)) {
  checks += 1;
  const disk = readFileSync(join(EX_DIR, `${name}.json`), 'utf8');
  if (disk !== `${pretty(frame)}\n`) fail(`examples/${name}.json out of date: rerun build.mjs`);
}
checks += 4;
if (readFileSync(join(HERE, 'schema/protocol.schema.json'), 'utf8') !== `${JSON.stringify(buildSchema(), null, 2)}\n`) fail('schema out of date');
if (readFileSync(join(HERE, 'protocol.d.ts'), 'utf8') !== buildDts()) fail('protocol.d.ts out of date');
if (readFileSync(join(EX_DIR, 'flow.reprise.ndjson'), 'utf8') !== buildFlow(fresh)) fail('flow.reprise.ndjson out of date');
const doc = readFileSync(join(HERE, 'PROTOCOL.md'), 'utf8');
if (fillDoc(doc, fresh) !== doc) fail('PROTOCOL.md out of date: rerun build.mjs');

// NDJSON flow: one valid frame per line.
const flow = readFileSync(join(EX_DIR, 'flow.reprise.ndjson'), 'utf8').split('\n').filter(Boolean);
for (const [i, line] of flow.entries()) {
  checks += 1;
  const f = JSON.parse(line);
  if (validate(f, { $ref: '#/$defs/ClientChannelFrame' }).length) fail(`flow.reprise.ndjson line ${i + 1} : invalid`);
}

// Every message of the model is described in PROTOCOL.md.
for (const m of [...Object.keys(M.requests), ...Object.keys(M.events), ...Object.keys(M.streams), ...Object.keys(M.clientFrames), ...Object.keys(M.decisionFrames), ...Object.keys(M.hookFrames), ...Object.keys(M.mcpFrames)]) {
  checks += 1;
  if (!doc.includes(`#### \`${m}\``)) fail(`PROTOCOL.md : section missing for ${m}`);
}

// --- Summary --------------------------------------------------------------------------------------
if (failures.length) {
  console.error(`${failures.length} failure(s) out of ${checks} checks:`);
  for (const f of failures.slice(0, 60)) console.error(`  - ${f}`);
  process.exit(1);
}
console.log(`OK: ${checks} checks, ${names.length} examples, ${readdirSync(INV).length} refused cases.`);
