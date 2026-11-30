/** Generate the immutable ABI with published Codama nodes: the market (event CPI) and the
 * Battle program (plain emit!), one target each. */
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, writeFileSync, mkdirSync, readdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createFromRoot, rootNode, programNode, eventNode, hiddenPrefixTypeNode, constantValueNode, fixedSizeTypeNode, bytesTypeNode, bytesValueNode, constantDiscriminatorNode, isNode, pdaNode, pdaLinkNode, instructionNode, instructionAccountNode, pdaValueNode } from 'codama';
import { rootNodeFromAnchor } from '@codama/nodes-from-anchor';
import { renderVisitor } from '@codama/renderers-js';

export function repoRoot() {
  let path = resolve(process.cwd());
  while (!existsSync(join(path, 'idl/market.json'))) {
    const parent = dirname(path);
    if (parent === path) throw new Error('Run inside the Flashpoint repository');
    path = parent;
  }
  return path;
}
const config = JSON.parse(readFileSync(join(repoRoot(), 'clients/ts/codama.json')));
// Read lazily: the market path must keep working where only market files exist.
const targets = {
  market: { config: () => config, idl: 'idl/market.json', out: 'clients/ts/src/generated', publishedPdas: () => PUBLISHED_PDAS, pdaRenames: () => PDA_RENAMES },
  battle: { config: () => JSON.parse(readFileSync(join(repoRoot(), 'clients/ts/codama.battle.json'))), idl: 'idl/battle.json', out: 'clients/ts/src/battle/chain/generated', publishedPdas: () => BATTLE_PDAS, pdaRenames: () => ({}) },
};
export const targetNames = Object.keys(targets);
export function targetOutput(name) { return join(repoRoot(), targets[name].out); }
export function targetIdl(name) { return join(repoRoot(), targets[name].idl); }
const options = { kitImportStrategy: 'rootOnly', importExtension: 'js', syncPackageJson: false, formatCode: false };
export function assertOptions(value) {
  if (JSON.stringify(value) !== JSON.stringify(options)) throw new Error('Frozen renderer options drift');
}

// Codama names a PDA that several instructions share after the first of them in
// IDL order, so a new instruction can rename a published helper (FP-064:
// close_claim_cursor took open_position's). Keep the published names.
const PUBLISHED_PDAS = ['config', 'openPositionPosition', 'position', 'referralAccrual', 'referralVault', 'referrerLedger', 'vault'];
const PDA_RENAMES = { closeClaimCursorPosition: 'openPositionPosition' };
const BATTLE_PDAS = ['config', 'entry', 'vault'];
/** @param {import('codama').ProgramNode} program @returns {import('codama').ProgramNode} */
function publishedPdaNames(program, published = PUBLISHED_PDAS, renames = PDA_RENAMES) {
  const rename = name => renames[name] ?? name;
  const pdas = program.pdas.map(pda => pdaNode({ ...pda, name: rename(pda.name) }));
  const instructions = program.instructions.map(instruction => instructionNode({ ...instruction, accounts: (instruction.accounts ?? []).map(account =>
    isNode(account.defaultValue, 'pdaValueNode') && isNode(account.defaultValue.pda, 'pdaLinkNode')
      ? instructionAccountNode({ ...account, defaultValue: pdaValueNode(pdaLinkNode(rename(account.defaultValue.pda.name)), account.defaultValue.seeds) })
      : account) }));
  const names = new Set(pdas.map(pda => pda.name));
  if (names.size !== pdas.length || published.some(name => !names.has(name))) throw new Error('Published PDA helper renamed or duplicated');
  return programNode({ ...program, pdas, instructions });
}

export function buildRoot(idl, digest, targetName = 'market') {
  const target = targets[targetName], config = target.config();
  if (digest !== config.idlSha256) throw new Error('Frozen IDL digest drift');
  for (const [kind, count] of Object.entries(config.inventory)) if (idl[kind]?.length !== count) throw new Error('IDL inventory drift: ' + kind);
  assertOptions(config.renderer);
  const anchor = rootNodeFromAnchor(idl);
  const converted = { ...anchor, program: publishedPdaNames(anchor.program, target.publishedPdas(), target.pdaRenames()) };
  // Event CPI (the market) wraps each event behind the anchor:event tag; plain emit! (Battle,
  // no eventCpiDomain) keeps the event's own discriminator at offset 0.
  // anchor-lang1.1.2 src/event.rs: SHA256("anchor:event")[..8]. Rust vectors
  // independently use EVENT_IX_TAG_LE from the locked crate, not this derivation.
  // Anchor stores the SHA prefix as a hexadecimal u64, then to_le_bytes().
  const tag = config.eventCpiDomain ? Buffer.from(createHash('sha256').update(config.eventCpiDomain).digest().subarray(0, 8)).reverse() : null;
  const constant = tag && constantValueNode(fixedSizeTypeNode(bytesTypeNode(), 8), bytesValueNode('base16', tag.toString('hex')));
  const events = converted.program.events.map(event => {
    if (event.discriminators.length !== 1 || event.discriminators[0].kind !== 'constantDiscriminatorNode' || event.discriminators[0].offset !== 0) throw new Error('Unsupported source event framing');
    if (!constant) return eventNode({ ...event, discriminators: event.discriminators.map(d => constantDiscriminatorNode(d.constant, d.offset)) });
    return eventNode({ ...event, data: hiddenPrefixTypeNode(event.data, [constant]), discriminators: [constantDiscriminatorNode(constant, 0), ...event.discriminators.map(d => constantDiscriminatorNode(d.constant, d.offset + 8))] });
  });
  // The converter inlines instruction argument structs. Retain their named
  // source type codecs by a types-only conversion of the same frozen IDL.
  const mappedNames = new Set([...converted.program.accounts, ...events, ...converted.program.definedTypes].map(n => n.name));
  const sourceTypes = rootNodeFromAnchor({ ...idl, instructions: [], accounts: [], events: [] }).program.definedTypes;
  const definedTypes = [...converted.program.definedTypes, ...sourceTypes.filter(n => !mappedNames.has(n.name))];
  const result = rootNode(programNode({ ...converted.program, events, definedTypes }), converted.additionalPrograms ?? []);
  const mapped = [...result.program.accounts, ...result.program.events, ...result.program.definedTypes].map(n => n.name);
  if (mapped.length !== config.inventory.types || new Set(mapped).size !== config.inventory.types) throw new Error('Source type mapping missing or duplicated');
  return result;
}

export async function generate(output, targetName = 'market') {
  const target = targets[targetName], config = target.config();
  const input = readFileSync(join(repoRoot(), target.idl));
  const digest = createHash('sha256').update(input).digest('hex');
  const root = buildRoot(JSON.parse(input.toString()), digest, targetName);
  await createFromRoot(root).accept(renderVisitor(output, { ...options, generatedFolder: '.' }));
  // Generic primitive policy over Codama's output. This changes no fields,
  // layouts, discriminators, or program economics. Kit's permissive Number
  // args and padded fixed bytes are unsuitable for the exact client boundary.
  for (const folder of ['instructions', 'accounts', 'events', 'types', 'pdas']) {
    for (const name of readdirSync(join(output, folder))) {
      if (!name.endsWith('.ts') || name === 'index.ts') continue;
      const path = join(output, folder, name);
      let source = readFileSync(path, 'utf8').replaceAll('number | bigint', 'bigint');
      const helpers = new Set();
      source = source.replace(/get(U64|U128|I64|I128)Encoder\(\)/g, (_, format) => {
        helpers.add('getExact' + format + 'Encoder'); return 'getExact' + format + 'Encoder()';
      });
      source = source.replace(/fixEncoderSize\(getBytesEncoder\(\), (\d+)\)/g, (_, size) => {
        helpers.add('getExactBytesEncoder'); return 'getExactBytesEncoder(' + size + ')';
      });
      source = source.replace(/(export function get(\w+)Decoder\([^)]*\):[^\n]+\{\s*return )([^;]+)(;\s*\})/g, (_, start, name, expression, end) => {
        helpers.add('canonicalDecoder'); return start + 'canonicalDecoder(' + expression + ', get' + name + 'Encoder())' + end;
      });
      if (helpers.size) source = "import { " + [...helpers].sort().join(', ') + " } from '../exact.js';\n" + source;
      writeFileSync(path, source);
    }
  }
  for (const [folder, nodes] of [['instructions', root.program.instructions], ['accounts', root.program.accounts], ['events', root.program.events], ['types', root.program.definedTypes]]) {
    for (const node of nodes) if (!existsSync(join(output, folder, node.name + '.ts'))) throw new Error('Missing generated ABI unit: ' + node.name);
  }
  mkdirSync(output, { recursive: true });
  const inventory = { schema: 'flashpoint.generated-abi/v1', idlSha256: digest, anchorVersion: config.anchorVersion, renderer: options, inventory: config.inventory, instructions: root.program.instructions.map(n => n.name), accounts: root.program.accounts.map(n => n.name), events: root.program.events.map(n => n.name), types: [...root.program.accounts, ...root.program.events, ...root.program.definedTypes].map(n => n.name).sort() };
  writeFileSync(join(output, 'inventory.json'), JSON.stringify(inventory, null, 2) + '\n');
  writeFileSync(join(output, 'canonical.ts'), `/** Canonical wire consumption: reject trailing bytes and non-Borsh tags. */
import type { ReadonlyUint8Array } from '@solana/kit';
export function decodeCanonical<T>(codec: {decode(bytes: ReadonlyUint8Array): T; encode(value: T): ReadonlyUint8Array}, bytes: ReadonlyUint8Array): T {
  const decoded = codec.decode(bytes);
  const encoded = codec.encode(decoded);
  if (encoded.length !== bytes.length || encoded.some((v, i) => v !== bytes[i])) throw new Error('Noncanonical ABI bytes');
  return decoded;
}
`);
  writeFileSync(join(output, 'exact.ts'), `/** Generated generic codec policy; no field layout is defined here. */
import { getU64Encoder, getU128Encoder, getI64Encoder, getI128Encoder, getBytesEncoder, fixEncoderSize, transformEncoder, type Decoder, type Encoder, type ReadonlyUint8Array } from '@solana/kit';
const bigintOnly = (value: bigint): bigint => {
  if (typeof value !== 'bigint') throw new Error('Wide ABI integers require BigInt');
  return value;
};
export const getExactU64Encoder = () => transformEncoder(getU64Encoder(), bigintOnly);
export const getExactU128Encoder = () => transformEncoder(getU128Encoder(), bigintOnly);
export const getExactI64Encoder = () => transformEncoder(getI64Encoder(), bigintOnly);
export const getExactI128Encoder = () => transformEncoder(getI128Encoder(), bigintOnly);
export const getExactBytesEncoder = (size: number) => transformEncoder(fixEncoderSize(getBytesEncoder(), size), (value: ReadonlyUint8Array) => {
  if (!(value instanceof Uint8Array) || value.length !== size) throw new Error('Fixed ABI bytes length');
  return value;
});
export function canonicalDecoder<T, D extends Decoder<T>>(decoder: D, encoder: Encoder<T>): D {
  const read = (bytes: ReadonlyUint8Array, offset = 0): [T, number] => {
    const [value, next] = decoder.read(bytes, offset);
    const encoded = encoder.encode(value);
    if (next - offset !== encoded.length || encoded.some((v, i) => v !== bytes[offset + i])) throw new Error('Noncanonical ABI bytes');
    return [value, next];
  };
  return {...decoder, read, decode(bytes: ReadonlyUint8Array, offset = 0) {
    const [value, next] = read(bytes, offset);
    if (next !== bytes.length) throw new Error('Trailing ABI bytes');
    return value;
  }} as D;
}
`);
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const name = process.argv[2] ?? 'market';
  if (!targets[name]) throw new Error('codegen target: market or battle');
  await generate(targetOutput(name), name);
}
