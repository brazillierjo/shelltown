#!/usr/bin/env node
// Validates an NDJSON file of frames against the protocol schema. Same minimal validator as shared/protocol/check.mjs,
// plus its cross rules: no absolute path or forbidden field towards a client, consistent capabilities, demo flagged.
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = dirname(fileURLToPath(import.meta.url));
const schema = JSON.parse(readFileSync(join(HERE, '../../../shared/protocol/schema/protocol.schema.json'), 'utf8'));
const typeOf = (v) => (v === null ? 'null' : Array.isArray(v) ? 'array' : typeof v);
function validate(v, s, path = '$', errors = []) {
  if (s.$ref) return validate(v, schema.$defs[s.$ref.replace('#/$defs/', '')], path, errors);
  if (s.anyOf) {
    const results = s.anyOf.map((sub) => validate(v, sub, path, []));
    if (!results.some((r) => r.length === 0)) errors.push(...results.reduce((a, b) => (a.length <= b.length ? a : b)));
    return errors;
  }
  if (s.const !== undefined && v !== s.const) errors.push(`${path}: expected ${JSON.stringify(s.const)}, received ${JSON.stringify(v)}`);
  if (s.enum && !s.enum.includes(v)) errors.push(`${path}: value ${JSON.stringify(v)} not in ${s.enum.join(', ')}`);
  if (s.type) {
    const t = typeOf(v);
    if (!(s.type === t || (s.type === 'integer' && t === 'number' && Number.isInteger(v)))) {
      errors.push(`${path}: type ${t}, expected ${s.type}`);
      return errors;
    }
  }
  if (typeof v === 'string') {
    if (s.pattern && !new RegExp(s.pattern, 'u').test(v)) errors.push(`${path}: does not match ${s.pattern}: ${v.slice(0, 60)}`);
    if (s.minLength !== undefined && [...v].length < s.minLength) errors.push(`${path}: too short`);
    if (s.maxLength !== undefined && [...v].length > s.maxLength) errors.push(`${path}: too long`);
  }
  if (typeof v === 'number') {
    if (s.minimum !== undefined && v < s.minimum) errors.push(`${path}: below ${s.minimum}`);
    if (s.maximum !== undefined && v > s.maximum) errors.push(`${path}: above ${s.maximum}`);
  }
  if (Array.isArray(v) && s.items) v.forEach((x, i) => validate(x, s.items, `${path}[${i}]`, errors));
  if (typeOf(v) === 'object' && (s.properties || s.additionalProperties !== undefined)) {
    for (const r of s.required ?? []) if (!(r in v)) errors.push(`${path}.${r}: missing`);
    for (const [k, x] of Object.entries(v)) {
      if (s.properties && k in s.properties) validate(x, s.properties[k], `${path}.${k}`, errors);
      else if (s.additionalProperties === false) errors.push(`${path}.${k}: unexpected field`);
      else if (s.additionalProperties && typeof s.additionalProperties === 'object') validate(x, s.additionalProperties, `${path}.${k}`, errors);
    }
  }
  return errors;
}

const FORBIDDEN = new Set(['pid', 'cwd', 'transcriptPath', 'transcript_path', 'socket', 'messagingSocketPath', 'behavior', 'updatedInput', 'updatedPermissions', 'fingerprint', 'token', 'email']);
const ABS = /(^|[\s"'(=])(\/Users\/|\/home\/|\/private\/|\/var\/folders\/|\/etc\/)/;
function walk(v, visit, path = '$') {
  if (Array.isArray(v)) v.forEach((x, i) => walk(x, visit, `${path}[${i}]`));
  else if (v && typeof v === 'object') for (const [k, x] of Object.entries(v)) { visit(k, x, `${path}.${k}`); walk(x, visit, `${path}.${k}`); }
}
// A conversation's content may quote a path: only the structural fields are checked.
const CONTENT = /\.(text|lines\[\d+\]|summary|output|data|snippet\[\d+\]\.text|activity)$/;

const lines = readFileSync(process.argv[2], 'utf8').split('\n').filter(Boolean);
let failures = 0;
const fail = (i, msg) => { failures += 1; if (failures <= 30) console.log(`line ${i + 1}: ${msg}`); };
for (const [i, line] of lines.entries()) {
  const frame = JSON.parse(line);
  // A response is validated against its method: the test knows which one, here we validate the general envelope.
  const errors = validate(frame, { $ref: '#/$defs/ClientChannelFrame' });
  if (errors.length) fail(i, `${frame.type} ${frame.event ?? frame.stream ?? ''}: ${errors.slice(0, 4).join('; ')}`);
  walk(frame, (k, x, p) => {
    if (FORBIDDEN.has(k)) fail(i, `forbidden key ${p}`);
    if (typeof x === 'string' && !CONTENT.test(p) && ABS.test(x)) fail(i, `absolute path at ${p}: ${x.slice(0, 60)}`);
    if (x && typeof x === 'object' && 'allowed' in x && 'modes' in x) {
      if (x.allowed === false && (x.modes.length !== 0 || !x.reason)) fail(i, `capability refused without a reason at ${p}`);
      if (x.allowed === true && x.modes.length === 0) fail(i, `capability granted without a mode at ${p}`);
    }
    if (x && typeof x === 'object' && 'appearanceSeed' in x && 'stateSource' in x) {
      if ((x.state === 'unknown' || x.state === 'error') && !x.stateReason) fail(i, `${x.id} in ${x.state} without a reason`);
      if (x.source === 'demo' && x.stateSource !== 'simulation') fail(i, `demo session without simulation: ${x.id}`);
      if (x.source !== 'demo' && x.stateSource === 'simulation') fail(i, `simulation outside demo: ${x.id}`);
    }
  });
}
if (failures) {
  console.log(`${failures} problem(s) out of ${lines.length} frames.`);
  process.exit(1);
}
console.log(`OK: ${lines.length} frames.`);
