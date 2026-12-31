// One program with the AI SDK. Started by run_lib.py: node aisdk_runs.mjs <scenario>
import { NodeSDK } from '@opentelemetry/sdk-node';
import { trace } from '@opentelemetry/api';
import { createOpenAICompatible } from '@ai-sdk/openai-compatible';
import { LegacyOpenTelemetry, OpenTelemetry } from '@ai-sdk/otel';
import { ToolLoopAgent, generateText, isStepCount, registerTelemetry, streamText, tool } from 'ai';
import { z } from 'zod';
import fs from 'node:fs';

const name = process.argv[2];
const instrumentations = [];
if (name === 'single_http_spans') {
  const { getNodeAutoInstrumentations } = await import('@opentelemetry/auto-instrumentations-node');
  instrumentations.push(getNodeAutoInstrumentations());
}
// The address, the protocol and the time between batches come from the usual variables OTEL_...
const sdk = new NodeSDK({ serviceName: 'shop-agent', instrumentations });
sdk.start();
registerTelemetry(name.endsWith('_legacy') ? new LegacyOpenTelemetry() : new OpenTelemetry());

const model = createOpenAICompatible({ name: 'fake', baseURL: process.env.MODEL_URL, apiKey: 'dummy', includeUsage: true })('scripted-model');

const note = (toolName, args) =>
  fs.appendFileSync(process.env.TOOL_LOG, JSON.stringify({ time: Date.now() / 1000, by: 'tool', tool: toolName, arguments: args }) + '\n');
const pause = ms => new Promise(done => setTimeout(done, ms));
const make = (toolName, description, shape, work) =>
  tool({ description, inputSchema: z.object(shape), execute: async args => { note(toolName, args); await pause(20 + Math.random() * 60); return work(args); } });

const tools = {
  readFile: make('readFile', 'Read a file', { path: z.string() }, ({ path }) => fs.readFileSync(path, 'utf8')),
  search: make('search', 'Search all files', { pattern: z.string(), limit: z.number().optional() }, ({ pattern }) =>
    fs.readFileSync('calc.py', 'utf8').split('\n').filter(line => line.includes(pattern)).join('\n')),
  editFile: make('editFile', 'Replace a text in a file', { path: z.string(), old: z.string(), new: z.string() }, args => {
    fs.writeFileSync(args.path, fs.readFileSync(args.path, 'utf8').replace(args.old, args.new));
    return 'changed';
  }),
  runTests: make('runTests', 'Run the tests', { verbose: z.boolean().optional() }, () =>
    fs.readFileSync('calc.py', 'utf8').includes('/ 10\n') ? '1 failed' : '2 passed'),
};
const agent = (id, more = {}) =>
  new ToolLoopAgent({ model, instructions: 'You are a careful programmer.', tools, stopWhen: isStepCount(20), maxRetries: 1, telemetry: { functionId: id }, ...more });
const ask = (which, task) => which.generate({ prompt: `Repair the function discount. ${task}` });

let client;
try {
  if (['single', 'single_legacy', 'single_http_spans', 'parallel', 'parallel_legacy', 'no_call', 'model_error', 'killed', 'invalid_call'].includes(name)) {
    await ask(agent('coder'), 'TASK-MAIN');
  } else if (name === 'single_default') {
    // As in the first example of the documentation: no option at all.
    await generateText({ model, tools, stopWhen: isStepCount(20), prompt: 'Repair the function discount. TASK-MAIN' });
  } else if (name === 'single_no_inputs') {
    await ask(agent('coder', { telemetry: { functionId: 'coder', recordInputs: false, recordOutputs: false } }), 'TASK-MAIN');
  } else if (name === 'stream' || name === 'stream_legacy') {
    const result = streamText({ model, tools, stopWhen: isStepCount(20), telemetry: { functionId: 'coder' }, prompt: 'Repair the function discount. TASK-MAIN' });
    for await (const _ of result.textStream);
  } else if (name === 'two_runs') {
    await ask(agent('coder'), 'TASK-A');
    await ask(agent('coder'), 'TASK-B');
  } else if (name === 'two_runs_same_time') {
    await Promise.all([ask(agent('coder'), 'TASK-A'), ask(agent('coder'), 'TASK-B')]);
  } else if (name === 'job' || name === 'job_legacy') {
    await trace.getTracer('evaluation').startActiveSpan('evaluate', async span => {
      for (const task of ['TASK-A', 'TASK-B', 'TASK-C']) await ask(agent('coder'), task);
      span.end();
    });
  } else if (name === 'subagent' || name === 'subagent_legacy') {
    const helper = agent('helper', { instructions: 'You are the helper SYSTEM-HELPER.' });
    const askHelper = tool({ description: 'Ask a helper', inputSchema: z.object({ task: z.string() }), execute: async args => {
      note('askHelper', args);
      return (await helper.generate({ prompt: args.task })).text;
    } });
    await ask(agent('coder', { tools: { ...tools, askHelper } }), 'TASK-MAIN');
  } else if (name === 'workflow') {
    // Two agents, one after the other, in a function of our own with a span, as "sequential processing" in the documentation.
    await trace.getTracer('shop').startActiveSpan('plan-and-code', async span => {
      const plan = await agent('planner', { instructions: 'You are the planner SYSTEM-PLANNER.' }).generate({ prompt: 'Plan it. TASK-PLAN' });
      await agent('coder').generate({ prompt: `${plan.text} TASK-MAIN` });
      span.end();
    });
  } else if (name === 'mcp' || name === 'mcp_traced_server') {
    const { createMCPClient } = await import('@ai-sdk/mcp');
    const { Experimental_StdioMCPTransport, StdioMCPTransport } = await import('@ai-sdk/mcp/mcp-stdio');
    const Transport = StdioMCPTransport ?? Experimental_StdioMCPTransport;
    client = await createMCPClient({ transport: new Transport({ command: process.env.SHOP_PYTHON, args: [process.env.SHOP], env: { ...process.env } }),
      // The Python server answers slowly to the first question of the client, which then mixes both ways to begin.
      protocolVersionDiscovery: name === 'mcp' });
    await ask(agent('coder', { tools: { ...tools, ...(await client.tools()) } }), 'TASK-MAIN');
  } else {
    throw new Error(`unknown scenario ${name}`);
  }
} catch (problem) {
  console.error('ended with', problem?.name, String(problem?.message).slice(0, 300));
}
await client?.close();
await sdk.shutdown();
console.log('finished');
