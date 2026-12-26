#!/usr/bin/env node
// Builds everything derived from model.mjs and examples.mjs:
//   schema/protocol.schema.json, protocol.d.ts, examples/*.json, tests/invalid/*.json, generated blocks of PROTOCOL.md.
// No dependencies. Usage: node shared/protocol/build.mjs
import { mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import * as M from './model.mjs';
import * as X from './examples.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));

// --- JSON formatting: one line as soon as it fits --------------------------------------------
export function pretty(v, indent = 0, width = 108) {
  const flat = JSON.stringify(v);
  if (flat === undefined) return 'null';
  if (typeof v !== 'object' || v === null || flat.length + indent <= width) return flat;
  const pad = ' '.repeat(indent + 2);
  const end = ' '.repeat(indent);
  if (Array.isArray(v)) {
    if (v.length === 0) return '[]';
    return `[\n${v.map((x) => pad + pretty(x, indent + 2, width)).join(',\n')}\n${end}]`;
  }
  const keys = Object.keys(v);
  if (keys.length === 0) return '{}';
  return `{\n${keys.map((k) => `${pad}${JSON.stringify(k)}: ${pretty(v[k], indent + 2 + k.length + 4, width).replace(/^\s+/, '')}`).join(',\n')}\n${end}}`;
}

// --- To JSON Schema ---------------------------------------------------------------------------
const stripOptional = (k) => k.replace(/\?$/, '');
function fieldsSchema(fields, omit = []) {
  const properties = {};
  const required = [];
  for (const [key, spec] of Object.entries(fields)) {
    const name = stripOptional(key);
    if (omit.includes(name)) continue;
    const [type, doc] = spec;
    properties[name] = { ...schema(type), description: doc };
    if (!key.endsWith('?')) required.push(name);
  }
  return { type: 'object', properties, required, additionalProperties: false };
}
function baseSchema(t) {
  switch (t.k) {
    case 'string': {
      const s = { type: 'string' };
      for (const key of ['pattern', 'minLength', 'maxLength']) if (t[key] !== undefined) s[key] = t[key];
      return s;
    }
    case 'integer':
    case 'number': {
      const s = { type: t.k };
      for (const key of ['minimum', 'maximum']) if (t[key] !== undefined) s[key] = t[key];
      return s;
    }
    case 'boolean': return { type: 'boolean' };
    case 'any': return {};
    case 'ref': return { $ref: `#/$defs/${t.name}` };
    case 'array': return { type: 'array', items: schema(t.items) };
    case 'map': return { type: 'object', additionalProperties: schema(t.values) };
    case 'enum': return { enum: t.values };
    case 'const': return { const: t.value };
    case 'union': return { anyOf: t.of.map(schema) };
    case 'object': return fieldsSchema(t.fields);
    case 'partial': {
      const s = fieldsSchema(M.types[t.of].type.fields, t.omit);
      return { ...s, required: [] };
    }
    default: throw new Error(`unknown type: ${t.k}`);
  }
}
function schema(t) {
  const s = baseSchema(t);
  return t.nullable ? { anyOf: [s, { type: 'null' }] } : s;
}

const RES_ERROR_TYPE = {
  k: 'object',
  fields: {
    type: [{ k: 'const', value: 'response' }, 'Response.'],
    id: [{ k: 'ref', name: 'RequestId' }, 'Echoes the request.'],
    ok: [{ k: 'const', value: false }, 'Failure.'],
    error: [{ k: 'ref', name: 'ProtocolError' }, 'Error.'],
  },
};
const PROTOCOL_ERROR = {
  doc: 'Error of a request. `message` contains neither a path nor a secret, and never repeats the content received.',
  type: {
    k: 'object',
    fields: {
      code: [{ k: 'enum', values: Object.keys(M.errorCodes) }, 'Stable code.'],
      message: [{ k: 'string' }, 'Short text, in the negotiated language.'],
      retryable: [{ k: 'boolean' }, 'Retrying may succeed.'],
      'retryAfterMs?': [{ k: 'ref', name: 'DurationMs' }, 'Suggested delay.'],
      'reason?': [{ k: 'ref', name: 'Label' }, 'Readable reason, taken from the capability concerned.'],
    },
  },
};
const ALL_TYPES = { ...M.types, ProtocolError: PROTOCOL_ERROR };

const lit = (value) => ({ k: 'const', value });
const objOf = (fields) => ({ k: 'object', fields });
const isFields = (x) => x && x.k === undefined; // Bare object of fields.
const asType = (x) => (isFields(x) ? objOf(x) : x);

export function requestFrameType(method, spec) {
  return objOf({
    type: [lit('request'), 'Request.'],
    id: [{ k: 'ref', name: 'RequestId' }, 'Correlation identifier.'],
    method: [lit(method), 'Method.'],
    params: [asType(spec.params), 'Parameters.'],
  });
}
export function responseFrameType(spec) {
  return objOf({
    type: [lit('response'), 'Response.'],
    id: [{ k: 'ref', name: 'RequestId' }, 'Echoes the request.'],
    ok: [lit(true), 'Success.'],
    result: [asType(spec.result), 'Result.'],
  });
}
export function eventFrameType(name, spec) {
  return objOf({
    type: [lit('event'), 'Event.'],
    seq: [{ k: 'ref', name: 'Seq' }, 'Number.'],
    at: [{ k: 'ref', name: 'Timestamp' }, 'Time.'],
    event: [lit(name), 'Name.'],
    'actor?': [{ k: 'ref', name: 'Actor', nullable: true }, 'Who caused it, if known.'],
    data: [asType(spec.data), 'Content.'],
  });
}
export function streamFrameType(name, spec) {
  return objOf({
    type: [lit('stream'), 'Ephemeral stream.'],
    stream: [lit(name), 'Name.'],
    data: [asType(spec.data), 'Content.'],
  });
}
export function envelopeFrameType(typeName, spec) {
  return objOf({ type: [lit(typeName), 'Frame type.'], ...spec.fields });
}

export function buildSchema() {
  const $defs = {};
  for (const [name, def] of Object.entries(ALL_TYPES)) $defs[name] = { description: def.doc, ...schema(def.type) };
  const client = [];
  const decision = [];
  const hook = [];
  const mcp = [];
  const add = (list, name, t, doc) => {
    $defs[name] = { description: doc, ...schema(t) };
    list.push({ $ref: `#/$defs/${name}` });
  };
  for (const [name, spec] of Object.entries(M.clientFrames)) add(client, `Frame.${name}`, envelopeFrameType(name, spec), spec.doc);
  for (const [method, spec] of Object.entries(M.requests)) {
    add(client, `Req.${method}`, requestFrameType(method, spec), spec.doc);
    add(client, `Res.${method}`, responseFrameType(spec), `Response to ${method}.`);
  }
  add(client, 'Res.error', RES_ERROR_TYPE, 'Failed response, for any method.');
  for (const [name, spec] of Object.entries(M.events)) add(client, `Evt.${name}`, eventFrameType(name, spec), spec.doc);
  for (const [name, spec] of Object.entries(M.streams)) add(client, `Str.${name}`, streamFrameType(name, spec), spec.doc);
  for (const [name, spec] of Object.entries(M.decisionFrames)) add(decision, `Frame.${name}`, envelopeFrameType(name, spec), spec.doc);
  for (const [name, spec] of Object.entries(M.hookFrames)) add(hook, `Frame.${name}`, envelopeFrameType(name, spec), spec.doc);
  for (const [name, spec] of Object.entries(M.mcpFrames)) add(mcp, `Frame.${name}`, envelopeFrameType(name, spec), spec.doc);
  $defs.ClientChannelFrame = { description: 'Any frame of the client channel.', anyOf: client };
  $defs.DecisionChannelFrame = { description: 'Any frame of the decision channel.', anyOf: decision };
  $defs.HookChannelFrame = { description: 'Any frame of the hook channel.', anyOf: hook };
  $defs.McpChannelFrame = { description: 'Any frame of the MCP helper channel.', anyOf: mcp };
  return {
    $schema: 'https://json-schema.org/draft/2020-12/schema',
    $id: 'urn:shelltown:protocol:v1',
    title: `Shelltown protocol v${M.VERSION.major}.${M.VERSION.minor}`,
    description: 'File generated by build.mjs from model.mjs. The schema describes what a sender is allowed to write: a reader of the client channel also ignores any unknown field.',
    anyOf: [{ $ref: '#/$defs/ClientChannelFrame' }, { $ref: '#/$defs/DecisionChannelFrame' }, { $ref: '#/$defs/HookChannelFrame' }, { $ref: '#/$defs/McpChannelFrame' }],
    $defs,
  };
}

// --- To TypeScript ----------------------------------------------------------------------------
function tsInline(t, indent) {
  let out;
  switch (t.k) {
    case 'string': out = 'string'; break;
    case 'integer':
    case 'number': out = 'number'; break;
    case 'boolean': out = 'boolean'; break;
    case 'any': out = 'unknown'; break;
    case 'ref': out = t.name; break;
    case 'array': {
      const inner = tsInline(t.items, indent);
      out = /[|\n]/.test(inner) && !inner.startsWith('{') ? `(${inner})[]` : `${inner}[]`;
      break;
    }
    case 'map': out = `Record<string, ${tsInline(t.values, indent)}>`; break;
    case 'enum': out = t.values.map((v) => JSON.stringify(v)).join(' | '); break;
    case 'const': out = JSON.stringify(t.value); break;
    case 'union': out = t.of.map((x) => tsInline(x, indent)).join(' | '); break;
    case 'object': out = tsFields(t.fields, indent); break;
    case 'partial': out = `Partial<Omit<${t.of}, ${t.omit.map((x) => JSON.stringify(x)).join(' | ')}>>`; break;
    default: throw new Error(`unknown type: ${t.k}`);
  }
  return t.nullable ? `${out} | null` : out;
}
function tsFields(fields, indent) {
  const entries = Object.entries(fields);
  if (entries.length === 0) return 'Record<string, never>';
  const pad = ' '.repeat(indent + 2);
  const lines = ['{'];
  for (const [key, [type, doc]] of entries) {
    if (doc) lines.push(`${pad}// ${doc}`);
    const name = stripOptional(key);
    const safe = /^[A-Za-z_$][\w$]*$/.test(name) ? name : JSON.stringify(name);
    lines.push(`${pad}${safe}${key.endsWith('?') ? '?' : ''}: ${tsInline(type, indent + 2)};`);
  }
  lines.push(`${' '.repeat(indent)}}`);
  return lines.join('\n');
}
function tsNamed(name, def) {
  const head = def.doc ? `// ${def.doc}\n` : '';
  if (def.type.k === 'object') return `${head}interface ${name} ${tsFields(def.type.fields, 0)}`;
  return `${head}type ${name} = ${tsInline(def.type, 0)};`;
}
const TS_METHOD = (x) => tsInline(asType(x), 0);

export function buildDts() {
  const out = [
    `// Types of the Shelltown protocol v${M.VERSION.major}.${M.VERSION.minor}.`,
    '// File generated by build.mjs from model.mjs: do not edit by hand.',
    '',
  ];
  for (const [name, def] of Object.entries(ALL_TYPES)) {
    out.push(tsNamed(name, def).replace(/^(interface|type) /m, 'export $1 '), '');
  }
  const section = (title, entries) => {
    out.push(`export interface ${title} {`);
    for (const [k, v] of entries) out.push(`  ${JSON.stringify(k)}: ${v.replace(/\n/g, '\n  ')};`);
    out.push('}', '');
  };
  section('Requests', Object.entries(M.requests).map(([k, s]) => [k, `{ params: ${TS_METHOD(s.params)}; result: ${TS_METHOD(s.result)} }`]));
  section('Events', Object.entries(M.events).map(([k, s]) => [k, TS_METHOD(s.data)]));
  section('Streams', Object.entries(M.streams).map(([k, s]) => [k, TS_METHOD(s.data)]));
  const frames = (title, table) => {
    section(title, Object.entries(table).map(([k, s]) => [k, TS_METHOD(s.fields)]));
  };
  frames('ClientFrames', M.clientFrames);
  frames('DecisionFrames', M.decisionFrames);
  frames('HookFrames', M.hookFrames);
  frames('McpFrames', M.mcpFrames);
  return `${out.join('\n')}\n`;
}

// --- Examples -----------------------------------------------------------------------------------
const T = 1794020000000;
export function buildExamples() {
  const files = {};
  const conn = { kind: 'principal', principalId: 'prn_local', connectionId: 'con_01JC8ZHOST' };
  // Envelope frames.
  for (const [key, frame] of Object.entries(X.frameExamples)) {
    let file = key;
    if (frame.type.startsWith('surface.') || frame.type.startsWith('gesture.')) file = `decision.${frame.type}`;
    files[file] = frame;
  }
  // Requests and responses.
  let n = 1000;
  for (const [method, ex] of Object.entries(X.requestExamples)) {
    n += 1;
    const id = `c-${n}`;
    files[`client.req.${method}`] = { type: 'request', id, method, params: ex.params };
    files[`client.res.${method}`] = { type: 'response', id, ok: true, result: ex.result };
  }
  // Errors.
  for (const [file, error] of Object.entries(X.errorExamples)) {
    n += 1;
    files[file] = { type: 'response', id: `c-${n}`, ok: false, error };
  }
  // Events.
  let seq = 40140;
  const withActor = new Set(['room.updated', 'task.added', 'settings.updated', 'draft.updated', 'gesture.updated', 'demo.updated']);
  for (const [name, data] of Object.entries(X.eventExamples)) {
    seq += 1;
    const useSeq = name === 'message.upserted' ? data.message.rev : seq;
    const frame = { type: 'event', seq: useSeq, at: T + (seq - 40140) * 10, event: name };
    if (withActor.has(name)) frame.actor = conn;
    frame.data = data;
    files[`client.evt.${name}`] = frame;
  }
  // Ephemeral streams.
  for (const [name, data] of Object.entries(X.streamExamples)) {
    files[`client.str.${name}`] = { type: 'stream', stream: name, data };
  }
  return files;
}

// Real flow on the wire: one frame per line.
export function buildFlow(files) {
  const lines = [
    files['client.hello-reprise'],
    files['client.welcome-reprise'],
    files['client.evt.session.updated'],
    files['client.evt.permission.requested'],
    files['client.synced'],
    files['client.req.transcript.subscribe'],
    files['client.res.transcript.subscribe'],
    files['client.evt.message.upserted'],
    files['client.str.terminal.frame'],
    files['client.heartbeat'],
  ];
  return `${lines.map((x) => JSON.stringify(x)).join('\n')}\n`;
}

// --- Documentation ------------------------------------------------------------------------------
const code = (lang, text) => `\`\`\`${lang}\n${text}\n\`\`\``;
const FOLD_OVER = 45; // Beyond this, the example is folded in the rendering.
const ex = (files, key) => {
  if (!files[key]) throw new Error(`example missing: ${key}`);
  const text = pretty(files[key]);
  const lines = text.split('\n').length;
  if (lines <= FOLD_OVER) return code('json', text);
  return `<details><summary>\`examples/${key}.json\` : ${lines} lines</summary>\n\n${code('json', text)}\n\n</details>`;
};
function renderTypes(names) {
  return code('ts', names.map((n) => {
    if (!ALL_TYPES[n]) throw new Error(`type inconnu : ${n}`);
    return tsNamed(n, ALL_TYPES[n]);
  }).join('\n\n'));
}
function renderRequest(method, spec, files) {
  const lines = [`#### \`${method}\``, '', spec.doc, '', `Scope: \`${spec.scope}\`.`, ''];
  lines.push(code('ts', `// Parameters\ntype Params = ${TS_METHOD(spec.params)};\n\n// Result\ntype Result = ${TS_METHOD(spec.result)};`), '');
  if (spec.rules && spec.rules.length) {
    lines.push('Rules:', '', ...spec.rules.map((r) => `- ${r}`), '');
  }
  if (spec.errors && spec.errors.length) lines.push(`Specific errors: ${spec.errors.map((e) => `\`${e}\``).join(', ')}.`, '');
  lines.push('Example:', '', ex(files, `client.req.${method}`), '', ex(files, `client.res.${method}`));
  return lines.join('\n');
}
function renderEvent(name, spec, files) {
  return [
    `#### \`${name}\``, '', spec.doc, '', `Audience: ${spec.audience}.`, '',
    code('ts', `type Data = ${TS_METHOD(spec.data)};`), '',
    'Example:', '', ex(files, `client.evt.${name}`),
  ].join('\n');
}
function renderStream(name, spec, files) {
  return [
    `#### \`${name}\``, '', spec.doc, '', `Audience: ${spec.audience}.`, '',
    code('ts', `type Data = ${TS_METHOD(spec.data)};`), '',
    'Example:', '', ex(files, `client.str.${name}`),
  ].join('\n');
}
function fileForFrame(key) {
  if (key.startsWith('surface.') || key.startsWith('gesture.')) return `decision.${key}`;
  return key;
}
function renderFrame(name, spec, files, prefix, extra = []) {
  const file = prefix ? `${prefix}.${name}` : fileForFrame(name);
  const lines = [
    `#### \`${name}\``, '', spec.doc, '', `Direction: ${spec.dir}.`, '',
    code('ts', `type Frame = ${TS_METHOD({ type: [lit(name), 'Frame type.'], ...spec.fields })};`), '',
    'Example:', '',
  ];
  lines.push(ex(files, file));
  for (const key of extra) lines.push('', ex(files, key));
  return lines.join('\n');
}
function renderIndex() {
  const rows = [
    '| Direction | Frame | Role |',
    '|---|---|---|',
  ];
  for (const [k, s] of Object.entries(M.clientFrames)) rows.push(`| ${s.dir} | \`${k}\` | ${firstSentence(s.doc)} |`);
  rows.push('| client → engine | `request` | Request correlated by `id`. |');
  rows.push('| engine → client | `response` | Response to a request. |');
  rows.push('| engine → client | `event` | Numbered event. |');
  rows.push('| engine → client | `stream` | Ephemeral stream, without a number. |');
  return rows.join('\n');
}
const firstSentence = (s) => s.split(/(?<=[.!?])\s/)[0].replace(/\|/g, '\\|');
function renderScopes() {
  return ['| Scope | Allows |', '|---|---|', ...Object.entries(M.scopesDoc).map(([k, v]) => `| \`${k}\` | ${v} |`)].join('\n');
}
function renderErrors() {
  return [
    '| Code | Meaning | Retry |', '|---|---|---|',
    ...Object.entries(M.errorCodes).map(([k, [doc, retry]]) => `| \`${k}\` | ${doc} | ${retry ? 'yes' : 'no'} |`),
  ].join('\n');
}
function renderRequestTable() {
  return [
    '| Method | Scope | Role |', '|---|---|---|',
    ...Object.entries(M.requests).map(([k, s]) => `| [\`${k}\`](#${k.replace(/\./g, '').toLowerCase()}) | \`${s.scope}\` | ${firstSentence(s.doc)} |`),
  ].join('\n');
}
function renderEventTable() {
  return [
    '| Event | Audience | Role |', '|---|---|---|',
    ...Object.entries(M.events).map(([k, s]) => `| [\`${k}\`](#${k.replace(/\./g, '').toLowerCase()}) | ${s.audience} | ${firstSentence(s.doc)} |`),
  ].join('\n');
}
function renderFingerprintVector() {
  const input = X.fingerprintInputForPermission(X.permissionRequest);
  return [
    code('json', pretty(input)), '',
    'Canonical form (JCS), on one line:', '',
    code('text', X.jcs(input)), '',
    `Expected SHA-256: \`${X.permissionRequest.fingerprint.value}\``,
  ].join('\n');
}

export function renderZone(cmd, args, files) {
  switch (cmd) {
    case 'types': return renderTypes(args);
    case 'index': return renderIndex();
    case 'scopes': return renderScopes();
    case 'errors': return renderErrors();
    case 'request-table': return renderRequestTable();
    case 'event-table': return renderEventTable();
    case 'fingerprint-vector': return renderFingerprintVector();
    case 'example': return args.map((k) => ex(files, k)).join('\n\n');
    case 'requests':
      return Object.entries(M.requests).filter(([, s]) => args.includes(s.group)).map(([k, s]) => renderRequest(k, s, files)).join('\n\n');
    case 'events':
      return Object.entries(M.events).filter(([, s]) => args.includes(s.group)).map(([k, s]) => renderEvent(k, s, files)).join('\n\n');
    case 'streams':
      return Object.entries(M.streams).map(([k, s]) => renderStream(k, s, files)).join('\n\n');
    case 'client-frames':
      return args.map((k) => renderFrame(k, M.clientFrames[k], files, 'client', k === 'hello' ? ['client.hello-reprise'] : k === 'welcome' ? ['client.welcome-reprise'] : [])).join('\n\n');
    case 'decision-frames':
      return args.map((k) => renderFrame(k, M.decisionFrames[k], files, null)).join('\n\n');
    case 'hook-frames':
      return args.map((k) => renderFrame(k, M.hookFrames[k], files, null)).join('\n\n');
    case 'mcp-frames':
      return args.map((k) => renderFrame(k, M.mcpFrames[k], files, null)).join('\n\n');
    default: throw new Error(`unknown zone: ${cmd}`);
  }
}

export function fillDoc(text, files) {
  return text.replace(/<!-- gen:([a-z-]+)((?: [^\s]+)*) -->[\s\S]*?<!-- \/gen -->/g, (_, cmd, rawArgs) => {
    const args = rawArgs.trim() ? rawArgs.trim().split(/\s+/) : [];
    return `<!-- gen:${cmd}${rawArgs} -->\n${renderZone(cmd, args, files)}\n<!-- /gen -->`;
  });
}

// --- Execution ----------------------------------------------------------------------------------
if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const files = buildExamples();
  mkdirSync(join(HERE, 'schema'), { recursive: true });
  writeFileSync(join(HERE, 'schema/protocol.schema.json'), `${JSON.stringify(buildSchema(), null, 2)}\n`);
  writeFileSync(join(HERE, 'protocol.d.ts'), buildDts());
  const exDir = join(HERE, 'examples');
  mkdirSync(exDir, { recursive: true });
  for (const f of readdirSync(exDir)) rmSync(join(exDir, f));
  for (const [name, frame] of Object.entries(files)) writeFileSync(join(exDir, `${name}.json`), `${pretty(frame)}\n`);
  writeFileSync(join(exDir, 'flow.reprise.ndjson'), buildFlow(files));
  const invDir = join(HERE, 'tests/invalid');
  mkdirSync(invDir, { recursive: true });
  for (const f of readdirSync(invDir)) rmSync(join(invDir, f));
  for (const [name, spec] of Object.entries(X.invalidExamples)) writeFileSync(join(invDir, `${spec.family}.${name}.json`), `${pretty(spec.frame)}\n`);
  const docPath = join(HERE, 'PROTOCOL.md');
  const doc = readFileSync(docPath, 'utf8');
  writeFileSync(docPath, fillDoc(doc, files));
  console.log(`examples: ${Object.keys(files).length}, invalid cases: ${Object.keys(X.invalidExamples).length}`);
}
