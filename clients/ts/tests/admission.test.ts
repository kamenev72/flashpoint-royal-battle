import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync, mkdtempSync, mkdirSync, cpSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';
import { createHash } from 'node:crypto';
import { buildRoot, assertOptions, repoRoot } from '../tools/codegen.mjs';
import { schemaExpression, renderWire } from '../tools/generate-wire.mjs';
import { z } from 'zod';
import { localhostRpc } from '../src/config.js';

const idlFile = join(repoRoot(), 'idl/market.json');

test('changed_idl_or_generator_options_fail_drift', () => {
  const idl = readFileSync(idlFile);
  const converted = buildRoot(JSON.parse(idl.toString()), createHash('sha256').update(idl).digest('hex'));
  assert.equal(converted.program.instructions!.length, 26);
  assert.equal(converted.program.accounts!.length, 8);
  assert.equal(converted.program.events!.length, 18);
  assert.equal(converted.program.definedTypes!.length + converted.program.accounts!.length + converted.program.events!.length, 34);
  const changed = JSON.parse(idl.toString());
  changed.instructions.pop();
  assert.throws(() => buildRoot(changed, createHash('sha256').update(JSON.stringify(changed)).digest('hex')));
  assert.throws(() => assertOptions({ kitImportStrategy: 'granular', importExtension: 'js' }));
  for (const event of converted.program.events!) {
    assert.equal(event.discriminators!.length, 2);
    assert.deepEqual(event.discriminators!.map((d: { offset: number }) => d.offset), [0, 8]);
  }
});

test('unsupported_wire_schema_keyword_is_refused', () => {
  for (const schema of [{ type: 'number' }, { type: 'string', format: 'decimal' }, { type: 'object', properties: {} }, { type: 'string', oneOf: [] }, { $ref: 'https://foreign.test/schema' }, { type: 'string', nullable: true }]) assert.throws(() => schemaExpression(schema));
  const expression = schemaExpression({ type: 'string', pattern: '^(0|[1-9][0-9]*)$', 'x-atomic-max': '18446744073709551615' });
  assert.match(expression, /BigInt/);
  assert.match(expression, /18446744073709551615/);
  assert.match(schemaExpression({ type: ['string', 'null'] }), /nullable/);
});

test('rpc_admission_rejects_dns_and_nonliteral_loopback_spellings', () => {
  assert.equal(localhostRpc('http://127.0.0.1:8899'), 'http://127.0.0.1:8899/');
  assert.equal(localhostRpc('http://[::1]:8899'), 'http://[::1]:8899/');
  for (const url of ['http://localhost:8899', 'http://127.1:8899', 'http://2130706433:8899', ' http://127.0.0.1:8899', 'http://user@127.0.0.1:8899', 'https://api.mainnet-beta.solana.com', 'http://127.0.0.1:8899/?redirect=remote']) assert.throws(() => localhostRpc(url));
});

test('wire_subset_rejects_ignored_keywords_and_missing_reference', () => {
  for (const schema of [{type:'string', items:{type:'string'}}, {type:'array',items:{type:'string'},pattern:'.'}, {type:'string','x-atomic-signed':true}, {type:'object',properties:{},required:[],additionalProperties:false,enum:['bad']}, {type:'string',pattern:'['}]) assert.throws(() => schemaExpression(schema));
  assert.throws(() => renderWire({openapi:'3.1.0',components:{schemas:{Missing:{$ref:'#/components/schemas/Absent'}}}}));
  assert.throws(() => renderWire({openapi:'3.1.0',components:{schemas:{}}}));
  const schemas = {
    Amount: {type:'string', 'x-atomic-max':'18446744073709551615'},
    Projection: {type:'object',properties:{amount:{$ref:'#/components/schemas/Amount'},labels:{type:'array',items:{type:['string','null'],enum:['one','two']}}},required:['amount','labels'],additionalProperties:false},
  };
  const source = renderWire({openapi:'3.1.0',components:{schemas}});
  const body = source.replace(/import .*;\n/, '').replaceAll('export const ', 'const ').replace(/export type [^\n]+\n/g, '');
  const runtime = new Function('z', body + ';return ProjectionSchema;')(z);
  assert.equal(runtime.parse({amount:'9007199254740993',labels:['one',null]}).amount,'9007199254740993');
  for (const amount of ['18446744073709551616','-1','01','1e3',1]) assert.throws(() => runtime.parse({amount,labels:[]}));
  assert.throws(() => runtime.parse({amount:'1',labels:[],unknown:'field'}));
});

test('generated_api_cannot_exist_without_the_wire_provider', () => {
  const fake = mkdtempSync(join(tmpdir(), 'fp003-wire-control-'));
  try {
    mkdirSync(join(fake,'idl'), {recursive:true});
    cpSync(join(repoRoot(),'idl/market.json'),join(fake,'idl/market.json'));
    mkdirSync(join(fake,'clients/ts'),{recursive:true});
    cpSync(join(repoRoot(),'clients/ts/codama.json'),join(fake,'clients/ts/codama.json'));
    cpSync(join(repoRoot(),'clients/ts/src/generated'),join(fake,'clients/ts/src/generated'),{recursive:true});
    mkdirSync(join(fake,'clients/ts/src/generated/api'),{recursive:true});
    writeFileSync(join(fake,'clients/ts/src/generated/api/stale.ts'),'export const stale = true;\n');
    const result=spawnSync(process.execPath,[fileURLToPath(new URL('../tools/check-generated.mjs',import.meta.url))],{cwd:fake,encoding:'utf8',timeout:60000});
    assert.equal(result.error,undefined);
    assert.notEqual(result.status,0,result.stdout);
    assert.match(result.stderr,/wire provider/i);
  } finally {rmSync(fake,{recursive:true,force:true});}
});

function wireRuntime(schema: unknown) {
  return new Function('z', 'return ' + schemaExpression(schema))(z);
}
const tagged = (kind: string, value: unknown) => ({type:'object',properties:{kind:{type:'string',enum:[kind]},value},required:['kind','value'],additionalProperties:false});

test('wire_bounded_primitives_and_arrays_validate_without_coercion', () => {
  const runtime = wireRuntime({type:'object',properties:{ok:{type:'boolean'},empty:{type:'null'},count:{type:'integer',minimum:0,maximum:8},values:{type:'array',items:{type:'integer',minimum:-2,maximum:2},minItems:1,maxItems:2}},required:['ok','empty','count','values'],additionalProperties:false});
  assert.deepEqual(runtime.parse({ok:false,empty:null,count:8,values:[-2,2]}),{ok:false,empty:null,count:8,values:[-2,2]});
  for (const change of [{ok:'false'},{ok:0},{empty:0},{count:8.1},{count:9},{count:-1},{count:'1'},{count:NaN},{count:Infinity},{values:[]},{values:[0,1,2]},{values:[3]}]) assert.throws(() => runtime.parse({ok:true,empty:null,count:1,values:[0],...change}));
  for (const schema of [{type:'number',minimum:0,maximum:1},{type:'integer'},{type:'integer',minimum:0},{type:'integer',minimum:0,maximum:Number.MAX_SAFE_INTEGER+1},{type:'integer',minimum:2,maximum:1},{type:'integer',minimum:0.5,maximum:1},{type:'boolean',enum:[true]},{type:'null',minimum:0},{type:'array',items:{type:'string'},minItems:-1},{type:'array',items:{type:'string'},minItems:2,maxItems:1}]) assert.throws(() => schemaExpression(schema));
});

test('wire_tagged_alternatives_are_closed_and_nullable', () => {
  const schema={oneOf:[tagged('known',{type:'integer',minimum:0,maximum:8}),tagged('unknown',{type:'null'}),{type:'null'}]};
  const runtime=wireRuntime(schema);
  assert.equal(runtime.parse(null),null);
  assert.deepEqual(runtime.parse({kind:'known',value:8}),{kind:'known',value:8});
  assert.deepEqual(runtime.parse({kind:'unknown',value:null}),{kind:'unknown',value:null});
  for (const value of [{kind:'known',value:null},{kind:'unknown',value:0},{kind:'other',value:0},{value:1},{kind:'known',value:1,extra:true}]) assert.throws(() => runtime.parse(value));
  for (const schema of [{oneOf:[]},{oneOf:[{type:'string'},{type:'null'}]},{oneOf:[tagged('same',{type:'null'}),tagged('same',{type:'boolean'})]},{oneOf:[{...tagged('x',{type:'null'}),required:['value']}]},{oneOf:[{...tagged('x',{type:'null'}),additionalProperties:true}]},{oneOf:[tagged('x',{type:'null'})],type:'object'}]) assert.throws(() => schemaExpression(schema));
});

test('wire_reference_controls_cover_every_tagged_alternative', () => {
  const document=(schemas: unknown)=>({openapi:'3.1.0',components:{schemas}});
  assert.throws(()=>renderWire(document({Choice:{oneOf:[tagged('ok',{type:'null'}),tagged('missing',{$ref:'#/components/schemas/Absent'})]}})),/Missing/);
  assert.throws(()=>renderWire(document({Choice:{oneOf:[tagged('ok',{type:'null'}),tagged('cycle',{$ref:'#/components/schemas/Other'})]},Other:{$ref:'#/components/schemas/Choice'}})),/Recursive/);
  const source=renderWire(document({Amount:{type:'string','x-atomic-max':'18446744073709551615'},Choice:{oneOf:[tagged('amount',{$ref:'#/components/schemas/Amount'}),tagged('unknown',{type:'null'})]}}));
  const body=source.replace(/import .*;\n/,'').replaceAll('export const ','const ').replace(/export type [^\n]+\n/g,'');
  const runtime=new Function('z',body+';return ChoiceSchema;')(z);
  assert.equal(runtime.parse({kind:'amount',value:'9007199254740993'}).value,'9007199254740993');
  assert.throws(()=>runtime.parse({kind:'amount',value:9007199254740993}));
});

test('wire_nullable_local_reference_reuses_one_closed_object_codec', () => {
  const reference={$ref:'#/components/schemas/SharedRow'};
  const nullable={anyOf:[reference,{type:'null'}],title:'Optional row',description:'One shared definition or null'};
  const reversed={...nullable,anyOf:[{type:'null'},reference]};
  assert.equal(schemaExpression(nullable),'z.lazy(() => SharedRowSchema).nullable()');
  assert.equal(schemaExpression(reversed),schemaExpression(nullable));
  const document=(value: unknown)=>({openapi:'3.1.0',components:{schemas:{
    SharedRow:{type:'object',properties:{amount:{type:'string','x-atomic-max':'18446744073709551615'}},required:['amount'],additionalProperties:false},
    Snapshot:{type:'object',properties:{row:value,rows:{type:'array',items:value}},required:['row','rows'],additionalProperties:false},
  }}});
  const source=renderWire(document(nullable));
  assert.equal(renderWire(document(reversed)),source);
  assert.equal(source.match(/export const SharedRowSchema = /g)?.length,1);
  const body=source.replace(/import .*;\n/,'').replaceAll('export const ','const ').replace(/export type [^\n]+\n/g,'');
  const runtime=new Function('z',body+';return SnapshotSchema;')(z);
  assert.deepEqual(runtime.parse({row:{amount:'9007199254740993'},rows:[null,{amount:'0'}]}),{row:{amount:'9007199254740993'},rows:[null,{amount:'0'}]});
  assert.deepEqual(runtime.parse({row:null,rows:[]}),{row:null,rows:[]});
  for (const value of [{},{amount:1},{amount:'18446744073709551616'},{amount:'01'},{amount:'0',extra:true},false,[],undefined]) {
    assert.throws(()=>runtime.parse({row:value,rows:[]}));
    assert.throws(()=>runtime.parse({row:null,rows:[value]}));
  }
  assert.throws(()=>runtime.parse({row:null,rows:[],extra:true}));
});

test('wire_anyof_refuses_every_shape_except_an_exact_local_reference_and_null', () => {
  const reference={$ref:'#/components/schemas/SharedRow'};
  const empty={type:'null'};
  for (const schema of [
    {anyOf:null},{anyOf:{}},{anyOf:[]},{anyOf:[reference]},{anyOf:[empty]},
    {anyOf:[empty,empty]},{anyOf:[reference,reference]},{anyOf:[reference,empty,empty]},
    {anyOf:[reference,empty,{type:'boolean'}]},{anyOf:[reference,null]},{anyOf:[reference,[]]},
    {anyOf:[reference,{type:['null']}]},{anyOf:[reference,{...empty,title:'Null'}]},
    {anyOf:[{...reference,description:'Ref sibling'},empty]},
    {anyOf:[{$ref:'https://foreign.test/schema'},empty]},{anyOf:[{$ref:''},empty]},
    {anyOf:[{$ref:'#/components/schemas/Bad-Name'},empty]},
    {anyOf:[{type:'string'},empty]},{anyOf:[{type:'boolean'},empty]},
    {anyOf:[{type:'object',properties:{},required:[],additionalProperties:false},empty]},
    {anyOf:[{oneOf:[tagged('x',empty)]},empty]},
    {anyOf:[{anyOf:[reference,empty]},empty]},
    {anyOf:[reference,empty],type:'object'},{anyOf:[reference,empty],oneOf:[tagged('x',empty)]},
    {anyOf:[reference,empty],required:[]},{anyOf:[reference,empty],additionalProperties:false},
    {anyOf:[reference,empty],nullable:true},{anyOf:[reference,empty],format:'object'},
    {anyOf:[reference,empty],title:0},{anyOf:[reference,empty],description:false},
    {$ref:'#/components/schemas/SharedRow',anyOf:[reference,empty]},
    {...reference,title:'Ref sibling'},
  ]) assert.throws(()=>schemaExpression(schema),JSON.stringify(schema));
});

test('wire_nullable_reference_graph_refuses_missing_and_recursive_nested_targets', () => {
  const document=(schemas: unknown)=>({openapi:'3.1.0',components:{schemas}});
  const nullable=(name: string)=>({anyOf:[{$ref:'#/components/schemas/'+name},{type:'null'}]});
  const nested=(value: unknown)=>({type:'object',properties:{rows:{type:['array','null'],items:value}},required:['rows'],additionalProperties:false});
  assert.throws(()=>renderWire(document({Choice:nullable('Absent')})),/Missing/);
  assert.throws(()=>renderWire(document({Choice:nested(nullable('Absent'))})),/Missing/);
  assert.throws(()=>renderWire(document({Choice:nullable('Choice')})),/Recursive/);
  assert.throws(()=>renderWire(document({Choice:nested(nullable('Choice'))})),/Recursive/);
  assert.throws(()=>renderWire(document({Choice:nested(nullable('Other')),Other:nested(nullable('Choice'))})),/Recursive/);
});
