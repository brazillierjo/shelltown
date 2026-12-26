#!/usr/bin/env node
// Generates shelltown-core/src/protocol/generated.rs from shared/protocol/model.mjs.
// model.mjs remains the single source: a type is never copied by hand.
// Usage: node engine/gen-protocol.mjs        (writes the file)
//        node engine/gen-protocol.mjs --print (writes to standard output, for the freshness test)
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import * as M from '../shared/protocol/model.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const OUT = join(HERE, 'shelltown-core/src/protocol/generated.rs');

const RESERVED = new Set(['type', 'ref', 'final', 'match', 'enum', 'struct', 'fn', 'use', 'mod', 'move', 'async', 'await', 'loop', 'where', 'in', 'as', 'self', 'box', 'abstract', 'become', 'do', 'override', 'priv', 'typeof', 'unsized', 'virtual', 'yield', 'try', 'macro', 'const', 'static', 'trait', 'impl', 'for', 'if', 'else', 'while', 'break', 'continue', 'return', 'pub', 'crate', 'super', 'dyn', 'let', 'mut', 'true', 'false']);

// Fields whose text depends on the language, without being a `Label`: they go through `LocalText`.
const LOCAL_TEXT = new Set(['ToolActivity.label', 'ToolBlock.label', 'ToolStat.label', 'PermissionSummary.toolLabel', 'Room.name', 'Subagent.currentTool', 'Session.activity']);
// Types written by hand in protocol/mod.rs or label.rs.
const HANDWRITTEN = new Set(['Label']);

const lits = new Map();
const out = [];
const emitted = new Set();
const pending = [];

const pascal = (s) => s.split(/[^A-Za-z0-9]+/).filter(Boolean).map((p) => p[0].toUpperCase() + p.slice(1)).join('');
const snake = (s) => {
  const r = s.replace(/[.\-]/g, '_').replace(/([a-z0-9])([A-Z])/g, '$1_$2').toLowerCase();
  return RESERVED.has(r) ? `${r}_` : r;
};
const stripOpt = (k) => k.replace(/\?$/, '');
const docLine = (d) => (d ? `/// ${d.replace(/\n/g, ' ')}\n` : '');

function litName(value) {
  const name = typeof value === 'string' ? `Lit${pascal(value)}` : typeof value === 'boolean' ? (value ? 'LitTrue' : 'LitFalse') : `LitN${value}`;
  lits.set(name, value);
  return name;
}

// Renders the Rust type of a description. `ctx` is used to name inline types.
function rustType(t, ctx, strict) {
  const base = rustBase(t, ctx, strict);
  return base;
}
function rustBase(t, ctx, strict) {
  switch (t.k) {
    case 'string': return 'String';
    case 'integer': return (t.minimum !== undefined && t.minimum >= 0) ? 'u64' : 'i64';
    case 'number': return 'f64';
    case 'boolean': return 'bool';
    case 'any': return 'serde_json::Value';
    case 'ref': return t.name;
    case 'array': return `Vec<${rustInner(t.items, ctx, strict)}>`;
    case 'map': return `std::collections::BTreeMap<String, ${rustInner(t.values, `${ctx}Value`, strict)}>`;
    case 'enum': { pending.push({ name: ctx, enum: t.values, doc: '' }); return ctx; }
    case 'const': return litName(t.value);
    case 'object': { pending.push({ name: ctx, fields: t.fields, doc: '', strict }); return ctx; }
    case 'union': {
      if (t.of.every((m) => m.k === 'ref' || m.k === 'object')) {
        pending.push({ name: ctx, union: t.of, doc: '', strict });
        return ctx;
      }
      return 'serde_json::Value';
    }
    case 'partial': return 'serde_json::Map<String, serde_json::Value>';
    default: throw new Error(`unknown type: ${t.k}`);
  }
}
function rustInner(t, ctx, strict) {
  const inner = rustBase(t, ctx, strict);
  return t.nullable ? `Option<${inner}>` : inner;
}

function emitFields(name, fields, strict) {
  let body = '';
  for (const [key, [type, doc]] of Object.entries(fields)) {
    const wire = stripOpt(key);
    const optional = key.endsWith('?');
    const nullable = !!type.nullable;
    const field = snake(wire);
    const qualified = `${name}.${wire}`;
    let ty = LOCAL_TEXT.has(qualified)
      ? (nullable ? 'crate::label::LocalText' : 'crate::label::LocalText')
      : rustBase(type, `${name}${pascal(wire)}`, strict);
    const attrs = [];
    if (field !== wire) attrs.push(`rename = "${wire}"`);
    if (optional && nullable) {
      ty = `Option<Option<${ty}>>`;
      attrs.push('default', 'skip_serializing_if = "Option::is_none"', 'deserialize_with = "crate::protocol::double_option"');
    } else if (optional) {
      ty = `Option<${ty}>`;
      attrs.push('default', 'skip_serializing_if = "Option::is_none"');
    } else if (nullable) {
      ty = `Option<${ty}>`;
      attrs.push('default');
    } else if (type.k === 'const') {
      attrs.push('default');
    }
    body += docLine(doc);
    if (attrs.length) body += `    #[serde(${attrs.join(', ')})]\n`;
    body += `    pub ${field}: ${ty},\n`;
  }
  return body;
}

function emitStruct(name, fields, doc, strict) {
  if (emitted.has(name)) return;
  emitted.add(name);
  const body = emitFields(name, fields, strict);
  const derives = Object.keys(fields).length === 0 ? 'Debug, Clone, Default, PartialEq, Serialize, Deserialize' : 'Debug, Clone, PartialEq, Serialize, Deserialize';
  out.push(`${docLine(doc)}#[derive(${derives})]\n${strict ? '#[serde(deny_unknown_fields)]\n' : ''}pub struct ${name} {\n${body}}\n`);
}

function emitEnum(name, values, doc) {
  if (emitted.has(name)) return;
  emitted.add(name);
  let body = '';
  const seen = new Set();
  for (const v of values) {
    let variant = pascal(String(v));
    if (/^[0-9]/.test(variant)) variant = `V${variant}`;
    if (seen.has(variant)) throw new Error(`duplicate variant ${name}::${variant}`);
    seen.add(variant);
    body += `    #[serde(rename = "${v}")]\n    ${variant},\n`;
  }
  out.push(`${docLine(doc)}#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]\npub enum ${name} {\n${body}}\n`);
  // Name on the wire, without going through serde.
  const arms = values.map((v) => {
    let variant = pascal(String(v));
    if (/^[0-9]/.test(variant)) variant = `V${variant}`;
    return `            ${name}::${variant} => "${v}",\n`;
  }).join('');
  out.push(`impl ${name} {\n    /// Value on the wire.\n    pub fn as_str(self) -> &'static str {\n        match self {\n${arms}        }\n    }\n}\n`);
}

function unionVariantName(member, index, ctx) {
  if (member.k === 'ref') return member.name;
  const fields = member.fields;
  for (const key of ['status', 'kind']) {
    if (fields[key] && fields[key][0].k === 'const') return pascal(String(fields[key][0].value));
  }
  return `V${index}`;
}

function emitUnion(name, of, doc, strict) {
  if (emitted.has(name)) return;
  emitted.add(name);
  let body = '';
  of.forEach((m, i) => {
    const variant = unionVariantName(m, i, name);
    const ty = m.k === 'ref' ? m.name : `${name}${variant}`;
    if (m.k !== 'ref') pending.push({ name: ty, fields: m.fields, doc: '', strict });
    body += `    ${variant}(${ty}),\n`;
  });
  out.push(`${docLine(doc)}#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]\n#[serde(untagged)]\npub enum ${name} {\n${body}}\n`);
}

function drain() {
  while (pending.length) {
    const p = pending.shift();
    if (p.enum) emitEnum(p.name, p.enum, p.doc);
    else if (p.union) emitUnion(p.name, p.union, p.doc, p.strict);
    else emitStruct(p.name, p.fields, p.doc, p.strict);
  }
}

function named(name, spec, strict) {
  if (HANDWRITTEN.has(name) || emitted.has(name)) return;
  const t = spec.type;
  switch (t.k) {
    case 'object': emitStruct(name, t.fields, spec.doc, strict); break;
    case 'enum': emitEnum(name, t.values, spec.doc); break;
    case 'union': emitUnion(name, t.of, spec.doc, strict); break;
    case 'string':
    case 'integer':
    case 'map':
    case 'partial':
      emitted.add(name);
      out.push(`${docLine(spec.doc)}pub type ${name} = ${rustBase(t, name, strict)};\n`);
      break;
    default: throw new Error(`unhandled named type: ${name} ${t.k}`);
  }
  drain();
}

const isFields = (x) => x && x.k === undefined;

// Strict types: they appear only in the frames read strictly by the engine.
const STRICT_NAMED = new Set(['Fingerprint', 'InputEvidence']);
for (const [name, spec] of Object.entries(M.types)) named(name, spec, STRICT_NAMED.has(name));

// Requests
const methodRows = [];
for (const [method, spec] of Object.entries(M.requests)) {
  const base = pascal(method);
  emitStruct(`${base}Params`, spec.params ?? {}, `Parameters of \`${method}\`. ${spec.doc}`, false);
  const res = spec.result ?? {};
  if (isFields(res)) emitStruct(`${base}Result`, res, `Result of \`${method}\`.`, false);
  else if (res.k === 'ref') out.push(`/// Result of \`${method}\`.\npub type ${base}Result = ${res.name};\n`);
  else emitUnion(`${base}Result`, res.of, `Result of \`${method}\`.`, false);
  drain();
  methodRows.push([method, spec.scope]);
}

// Events
const eventRows = [];
for (const [event, spec] of Object.entries(M.events)) {
  emitStruct(`${pascal(event)}Event`, spec.data, `Data of the event \`${event}\`. ${spec.doc}`, false);
  drain();
  eventRows.push(event);
}
// Ephemeral streams
for (const [stream, spec] of Object.entries(M.streams)) {
  emitStruct(`${pascal(stream)}Stream`, spec.data, `Data of the stream \`${stream}\`. ${spec.doc}`, false);
  drain();
}
// Envelopes
for (const [frame, spec] of Object.entries(M.clientFrames)) {
  emitStruct(`${pascal(frame)}Frame`, spec.fields, `Frame \`${frame}\`, ${spec.dir}. ${spec.doc}`, false);
  drain();
}
const INBOUND_DECISION = new Set(['decision.hello', 'decision.ack', 'decision.submit', 'surface.openSession', 'surface.openTerminal', 'gesture.submit']);
for (const [frame, spec] of Object.entries(M.decisionFrames)) {
  emitStruct(`${pascal(frame)}Frame`, spec.fields, `Frame \`${frame}\`, ${spec.dir}. ${spec.doc}`, INBOUND_DECISION.has(frame));
  drain();
}
const INBOUND_HOOK = new Set(['hook.observe', 'hook.permission', 'hook.withdraw']);
for (const [frame, spec] of Object.entries(M.hookFrames)) {
  emitStruct(`${pascal(frame)}Frame`, spec.fields, `Frame \`${frame}\`, ${spec.dir}. ${spec.doc}`, INBOUND_HOOK.has(frame));
  drain();
}
const INBOUND_MCP = new Set(['mcp.call']);
for (const [frame, spec] of Object.entries(M.mcpFrames)) {
  emitStruct(`${pascal(frame)}Frame`, spec.fields, `Frame \`${frame}\`, ${spec.dir}. ${spec.doc}`, INBOUND_MCP.has(frame));
  drain();
}

// Error codes
const errorEntries = Object.entries(M.errorCodes);
emitEnum('ErrorCode', errorEntries.map(([k]) => k), 'Stable error code.');
const retryArms = errorEntries.map(([k, [, retryable]]) => `            ErrorCode::${pascal(k)} => ${retryable},\n`).join('');

let header = `// GENERATED by engine/gen-protocol.mjs from shared/protocol/model.mjs. Do not edit by hand.
// Shelltown protocol v${M.VERSION.major}.${M.VERSION.minor}.
#![allow(missing_docs)]
use serde::{Deserialize, Serialize};
use super::lit_type;
use crate::label::Label;

/// Protocol version spoken by this engine.
pub const PROTOCOL_MAJOR: u64 = ${M.VERSION.major};
/// Minor version.
pub const PROTOCOL_MINOR: u64 = ${M.VERSION.minor};

/// All the methods of the client channel, with the scope they require.
pub const METHODS: &[(&str, WelcomeFrameScopes)] = &[
${methodRows.map(([m, s]) => `    ("${m}", WelcomeFrameScopes::${pascal(s)}),`).join('\n')}
];

/// All the numbered events.
pub const EVENTS: &[&str] = &[
${eventRows.map((e) => `    "${e}",`).join('\n')}
];

impl ErrorCode {
    /// Retrying may succeed.
    pub fn retryable(self) -> bool {
        match self {
${retryArms}        }
    }
}

`;

// Typed round trip of each message: used by the contract test with the protocol examples.
const rtArms = [];
for (const m of Object.keys(M.requests)) {
  const b = pascal(m);
  rtArms.push(`        ("params", "${m}") => rt::<${b}Params>(value),`);
  rtArms.push(`        ("result", "${m}") => rt::<${b}Result>(value),`);
}
for (const e of Object.keys(M.events)) rtArms.push(`        ("event", "${e}") => rt::<${pascal(e)}Event>(value),`);
for (const s of Object.keys(M.streams)) rtArms.push(`        ("stream", "${s}") => rt::<${pascal(s)}Stream>(value),`);
for (const f of [...Object.keys(M.clientFrames), ...Object.keys(M.decisionFrames), ...Object.keys(M.hookFrames), ...Object.keys(M.mcpFrames)]) rtArms.push(`        ("frame", "${f}") => rt::<${pascal(f)}Frame>(value),`);
const roundtrip = `/// Reads \`value\` with the type of this message, then writes it back. \`kind\`: params, result, event, stream, frame.
pub fn typed_roundtrip(kind: &str, name: &str, value: serde_json::Value) -> Result<serde_json::Value, String> {
    fn rt<T: Serialize + serde::de::DeserializeOwned>(value: serde_json::Value) -> Result<serde_json::Value, String> {
        let typed: T = serde_json::from_value(value).map_err(|e| e.to_string())?;
        serde_json::to_value(&typed).map_err(|e| e.to_string())
    }
    match (kind, name) {
${rtArms.join('\n')}
        _ => Err(format!("unknown message: {kind} {name}")),
    }
}

`;
const litLines = [...lits.entries()].map(([name, value]) => `lit_type!(${name}, ${JSON.stringify(value)});`).join('\n');
const text = `${header}${litLines}\n\n${roundtrip}${out.join('\n')}`;
if (process.argv.includes('--print')) process.stdout.write(text);
else writeFileSync(OUT, text);
