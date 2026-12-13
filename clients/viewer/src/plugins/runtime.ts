import type { BimboSdk } from '../sdk';
import { output, record, valuesFor, type Plugin, type Values } from './definition';

export interface Plan {
  patch: { baseRevision: number };
  createdIds: string[];
  updatedIds: string[];
  deletedIds: string[];
  diagnostics: { message: string }[];
}

async function read(b: BimboSdk, method: unknown, arg: unknown) {
  switch (method) {
    case 'inspect':
      if (typeof arg !== 'string' || !arg || arg.length > 256) throw Error('Expected an entity ID');
      return b.inspect(arg);
    case 'query': {
      if (arg !== undefined && !record(arg)) throw Error('Expected query options');
      const limit = arg?.limit ?? 200;
      if (!Number.isInteger(limit) || Number(limit) < 1 || Number(limit) > 1000)
        throw Error('Query limit is 1–1000');
      return b.query({ compact: true, ...arg, limit });
    }
    case 'report': {
      if (!['checks', 'clashes', 'quantities', 'coordination'].includes(String(arg)))
        throw Error('Invalid report');
      const result = await b.agent!.execute('bimbo_report', { report: arg });
      if (record(result) && result.isError) throw Error(String(result.error));
      return result;
    }
    default:
      throw Error('Unsupported plugin operation');
  }
}

// A fresh VM per invocation also keeps state from leaking between documents.
// The outer timeout remains effective if the guest doesn't yield, even in a native JS built-in.
function exchange(
  job: Values,
  onRead?: (method: unknown, arg: unknown) => Promise<unknown>,
): Promise<unknown> {
  const worker = new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' });
  let timer: number;
  const task = new Promise<unknown>((resolve, reject) => {
    timer = window.setTimeout(() => reject(Error('Plugin timed out')), 10000);
    let remaining = 32;
    worker.onerror = (e) => reject(Error(e.message || 'Plugin worker could not start'));
    worker.onmessage = async ({ data }) => {
      try {
        if (typeof data?.error === 'string') throw Error(data.error);
        if (data?.done === true) return resolve(data.value);
        if (!onRead || !data?.read || --remaining < 0) throw Error('Invalid or excessive plugin reads');
        const reply = JSON.stringify(await onRead(data.read.method, data.read.arg));
        if (reply.length > 4_000_000) throw Error('Narrow the query or request a smaller page');
        worker.postMessage(reply);
      } catch (error) {
        reject(error);
      }
    };
    worker.postMessage(job);
  });
  return task.finally(() => {
    clearTimeout(timer);
    worker.terminate();
  });
}

export async function checkSyntax(plugin: Plugin) {
  await exchange({ check: plugin.actions.map((a) => a.code) });
}

export async function runPlugin(
  b: BimboSdk,
  plugin: Plugin,
  action: string,
  input: unknown,
  guard: () => void,
) {
  const cmd = plugin.actions.find((a) => a.id === action);
  if (!cmd) throw Error('Unknown action');
  const values = valuesFor(plugin, input);
  guard();
  const context = (await b.agent!.execute('bimbo_context')) as Values;
  guard();
  const value = await exchange({ code: cmd.code, context, values }, async (method, arg) => {
    guard();
    const result = await read(b, method, arg);
    guard();
    if (record(result) && 'revision' in result && result.revision !== context.revision)
      throw Error('Stale read');
    return result;
  });
  guard();
  const result = output(value);
  let plan: Plan | undefined;
  if (result.intent) {
    plan = (await b.plan(result.intent)) as Plan;
    guard();
    if (plan.patch.baseRevision !== context.revision) throw Error('Stale preview');
  }
  return {
    docId: context.docId,
    revision: context.revision,
    action,
    values: valuesFor(plugin, { ...values, ...result.set }),
    result,
    plan,
  };
}
export type Run = Awaited<ReturnType<typeof runPlugin>>;
