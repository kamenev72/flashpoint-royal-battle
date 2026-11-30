/** Closed OpenAPI3.1 schemas own wire types and runtime validation together. */
import { existsSync, readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { repoRoot } from './codegen.mjs';

const allowed = new Set(['type', 'title', 'description', 'properties', 'required', 'additionalProperties', 'items', 'enum', '$ref', 'pattern', 'minLength', 'maxLength', 'x-atomic-max', 'x-atomic-signed', 'x-scale', 'x-units', 'minimum', 'maximum', 'minItems', 'maxItems', 'oneOf', 'anyOf']);
export function schemaExpression(schema) {
  if (!schema || typeof schema !== 'object' || Array.isArray(schema)) throw new Error('Schema must be an object');
  for (const key of Object.keys(schema)) if (!allowed.has(key)) throw new Error('Unsupported wire schema keyword: ' + key);
  if (schema.anyOf !== undefined) {
    if (Object.keys(schema).some(k => !['anyOf', 'title', 'description'].includes(k)) || !Array.isArray(schema.anyOf) || schema.anyOf.length !== 2) throw new Error('Unsupported nullable reference alternatives');
    for (const key of ['title', 'description']) if (schema[key] !== undefined && typeof schema[key] !== 'string') throw new Error('Invalid string annotation');
    const exactArm = (value, key) => value && typeof value === 'object' && !Array.isArray(value) && Object.keys(value).length === 1 && Object.hasOwn(value, key);
    const reference = schema.anyOf.find(value => exactArm(value, '$ref') && typeof value.$ref === 'string');
    const empty = schema.anyOf.find(value => exactArm(value, 'type') && value.type === 'null');
    if (!reference || !empty) throw new Error('Unsupported nullable reference alternatives');
    return schemaExpression(reference) + '.nullable()';
  }
  if (schema.oneOf !== undefined) {
    if (Object.keys(schema).some(k => !['oneOf', 'title', 'description'].includes(k)) || !Array.isArray(schema.oneOf) || !schema.oneOf.length) throw new Error('Unsupported tagged alternatives');
    for (const key of ['title', 'description']) if (schema[key] !== undefined && typeof schema[key] !== 'string') throw new Error('Invalid string annotation');
    const alternatives = schema.oneOf.filter(value => value?.type !== 'null');
    const nulls = schema.oneOf.length - alternatives.length;
    if (!alternatives.length || nulls > 1) throw new Error('Unsupported tagged alternatives');
    const tags = new Set();
    for (const alternative of alternatives) {
      const kind = alternative?.properties?.kind;
      if (alternative?.type !== 'object' || alternative.additionalProperties !== false || !alternative.required?.includes('kind') || kind?.type !== 'string' || !Array.isArray(kind.enum) || kind.enum.length !== 1 || typeof kind.enum[0] !== 'string' || tags.has(kind.enum[0])) throw new Error('Alternatives require distinct mandatory kind tags');
      tags.add(kind.enum[0]);
    }
    const expressions = schema.oneOf.map(value => schemaExpression(value));
    return expressions.length === 1 ? expressions[0] : 'z.union([' + expressions.join(',') + '])';
  }
  if (schema.$ref) {
    if (Object.keys(schema).length !== 1 || !/^#\/components\/schemas\/[A-Za-z][A-Za-z0-9]*$/.test(schema.$ref)) throw new Error('Unsupported reference');
    return 'z.lazy(() => ' + schema.$ref.split('/').at(-1) + 'Schema)';
  }
  if (Array.isArray(schema.type)) {
    if (schema.type.length !== 2 || schema.type[1] !== 'null') throw new Error('Unsupported union');
    return schemaExpression({ ...schema, type: schema.type[0] }) + '.nullable()';
  }
  const common = ['type', 'title', 'description'];
  const specific = {object: ['properties', 'required', 'additionalProperties'], array: ['items', 'minItems', 'maxItems'], boolean: [], null: [], integer: ['minimum', 'maximum'], string: ['enum', 'pattern', 'minLength', 'maxLength', 'x-atomic-max', 'x-atomic-signed', 'x-scale', 'x-units']}[schema.type];
  if (!specific || Object.keys(schema).some(k => ![...common, ...specific].includes(k))) throw new Error('Keyword does not apply to schema type');
  for (const key of ['title', 'description', 'x-units']) if (schema[key] !== undefined && typeof schema[key] !== 'string') throw new Error('Invalid string annotation');
  if (schema['x-scale'] !== undefined && (!Number.isSafeInteger(schema['x-scale']) || schema['x-scale'] < 0)) throw new Error('Invalid scale');
  if (schema['x-atomic-signed'] !== undefined && schema['x-atomic-max'] === undefined) throw new Error('Signed magnitude requires explicit maximum');
  let result;
  if (schema.type === 'boolean') result = 'z.boolean()';
  else if (schema.type === 'null') result = 'z.null()';
  else if (schema.type === 'integer') {
    if (!Number.isSafeInteger(schema.minimum) || !Number.isSafeInteger(schema.maximum) || schema.minimum > schema.maximum) throw new Error('Integer requires safe ordered bounds');
    result = 'z.number().int().min(' + schema.minimum + ').max(' + schema.maximum + ')';
  } else if (schema.type === 'object') {
    if (schema.additionalProperties !== false || !schema.properties || !Array.isArray(schema.required)) throw new Error('Objects must have a closed explicit shape');
    if (Array.isArray(schema.properties) || typeof schema.properties !== 'object' || schema.required.some(k => typeof k !== 'string' || !(k in schema.properties)) || new Set(schema.required).size !== schema.required.length) throw new Error('Required property not defined');
    const entries = Object.entries(schema.properties).map(([key, value]) => JSON.stringify(key) + ': ' + schemaExpression(value) + (schema.required.includes(key) ? '' : '.optional()'));
    result = 'z.strictObject({' + entries.join(',') + '})';
  } else if (schema.type === 'array') {
    if (!schema.items) throw new Error('Array items missing');
    result = 'z.array(' + schemaExpression(schema.items) + ')';
    for (const [key, method] of [['minItems', 'min'], ['maxItems', 'max']]) if (schema[key] !== undefined) {
      if (!Number.isSafeInteger(schema[key]) || schema[key] < 0) throw new Error('Invalid array bound');
      result += '.' + method + '(' + schema[key] + ')';
    }
    if (schema.minItems !== undefined && schema.maxItems !== undefined && schema.minItems > schema.maxItems) throw new Error('Unordered array bounds');
  } else if (schema.type === 'string') {
    result = 'z.string()';
    if (schema.enum) {
      if (!Array.isArray(schema.enum) || !schema.enum.length || schema.enum.some(v => typeof v !== 'string')) throw new Error('String enum required');
      result = 'z.enum(' + JSON.stringify(schema.enum) + ')';
    }
    if (schema.pattern !== undefined) {
      if (typeof schema.pattern !== 'string') throw new Error('Pattern must be string');
      new RegExp(schema.pattern);
      result += '.regex(new RegExp(' + JSON.stringify(schema.pattern) + '))';
    }
    for (const [key, method] of [['minLength', 'min'], ['maxLength', 'max']]) if (schema[key] !== undefined) {
      if (!Number.isSafeInteger(schema[key]) || schema[key] < 0) throw new Error('Invalid string bound');
      result += '.' + method + '(' + schema[key] + ')';
    }
    if (schema['x-atomic-max'] !== undefined) {
      const max = schema['x-atomic-max'];
      if (typeof max !== 'string' || !/^(0|[1-9][0-9]*)$/.test(max) || BigInt(max) > (1n << 128n) - 1n) throw new Error('Invalid atomic maximum');
      const signed = schema['x-atomic-signed'] === true;
      if (schema['x-atomic-signed'] !== undefined && typeof schema['x-atomic-signed'] !== 'boolean') throw new Error('Invalid signed metadata');
      result += '.refine(v => ' + (signed ? '/^(0|[1-9][0-9]*|-[1-9][0-9]*)$/' : '/^(0|[1-9][0-9]*)$/') + '.test(v) && (v.startsWith("-") ? -BigInt(v) : BigInt(v)) <= ' + max + 'n, "Atomic grammar or range")';
    }
  } else throw new Error('Unsupported wire schema type');
  return result;
}

export function renderWire(document) {
  if (!/^3\.1\.\d+$/.test(document.openapi ?? '') || !document.components?.schemas) throw new Error('OpenAPI3.1 schema owner missing');
  const rows = Object.entries(document.components.schemas);
  if (!rows.length) throw new Error('Empty wire schema inventory');
  for (const [name] of rows) if (!/^[A-Za-z][A-Za-z0-9]*$/.test(name)) throw new Error('Unsafe schema identifier');
  const schemas = document.components.schemas;
  function references(schema, path) {
    if (schema.$ref) {
      const name = schema.$ref.split('/').at(-1);
      if (!Object.hasOwn(schemas, name)) throw new Error('Missing local schema reference');
      if (path.includes(name)) throw new Error('Recursive wire schemas are unsupported');
      references(schemas[name], [...path, name]);
    }
    if (schema.properties) for (const value of Object.values(schema.properties)) references(value, path);
    if (schema.items) references(schema.items, path);
    if (schema.oneOf) for (const alternative of schema.oneOf) references(alternative, path);
    if (schema.anyOf) for (const alternative of schema.anyOf) references(alternative, path);
  }
  for (const [name, schema] of rows) { schemaExpression(schema); references(schema, [name]); }
  return '/* Generated from docs/api/openapi.json; do not edit. */\nimport { z } from "zod";\n' + rows.map(([name, schema]) => 'export const ' + name + 'Schema = ' + schemaExpression(schema) + ';\nexport type ' + name + ' = z.infer<typeof ' + name + 'Schema>;\n').join('');
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const source = join(repoRoot(), 'docs/api/openapi.json');
  if (!existsSync(source)) throw new Error('Backend wire provider not landed');
  const value = renderWire(JSON.parse(readFileSync(source)));
  const target = join(repoRoot(), 'clients/ts/src/generated/api/index.ts');
  if (process.argv.includes('--check')) {
    if (!existsSync(target) || readFileSync(target, 'utf8') !== value) throw new Error('Generated wire drift');
    console.log('generated wire GREEN');
  } else {
    mkdirSync(join(repoRoot(), 'clients/ts/src/generated/api'), { recursive: true });
    writeFileSync(target, value);
  }
}
