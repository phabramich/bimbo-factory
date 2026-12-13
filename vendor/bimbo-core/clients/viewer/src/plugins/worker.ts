// This worker owns one short-lived QuickJS heap. Only JSON crosses either boundary.
import { newQuickJSWASMModuleFromVariant } from 'quickjs-emscripten-core';
import variant from '@jitl/quickjs-singlefile-browser-release-sync';

interface Job {
  check?: string[];
  code?: string;
  context?: unknown;
  values?: unknown;
}

// Everything in this string runs inside QuickJS. There are no browser bindings there.
// A request is only serviced after the host has checked its method and arguments.
const bootstrap = `
const AsyncAction = (async () => {}).constructor;
const compile = code => new AsyncAction('bim', 'values', '"use strict";\\n' + code);
const session = (() => {
  const queue = [];
  let result;
  const read = (method, arg) => new Promise(resolve => queue.push({method, arg, resolve}));
  return {
    run(code, context, values) {
      const bim = { ...context,
        query: filter => read('query', filter),
        inspect: id => read('inspect', id),
        report: name => read('report', name),
      };
      compile(code)(bim, values).then(value => {
        result = { done: true, value };
      }, e => { result = { error: String(e) }; });
    },
    poll() {
      if (result) return JSON.stringify(result);
      if (!queue.length) throw Error('Action did not return a result');
      const { method, arg } = queue[0];
      return JSON.stringify({ read: { method, arg } });
    },
    resume(value) { queue.shift().resolve(value); }
  };
})();
`;

function readHost(request: unknown): Promise<string> {
  return new Promise((resolve) => {
    self.onmessage = (event) => resolve(event.data);
    self.postMessage(request);
  });
}

async function start(job: Job) {
  const wasm = await newQuickJSWASMModuleFromVariant(variant);
  const vm = wasm.newContext();
  vm.runtime.setMemoryLimit(32 * 1024 * 1024);
  vm.runtime.setMaxStackSize(512 * 1024);
  let deadline = performance.now() + 1200;
  vm.runtime.setInterruptHandler(() => performance.now() > deadline);
  function evaluate(source: string) {
    const handle = vm.unwrapResult(vm.evalCode(source, 'plugin.js', { type: 'global' }));
    try {
      return vm.typeof(handle) === 'string' ? vm.getString(handle) : '';
    } finally {
      handle.dispose();
    }
  }
  const literal = (value: unknown) => 'JSON.parse(' + JSON.stringify(JSON.stringify(value)) + ')';
  try {
    evaluate(bootstrap);
    if (job.check) {
      for (const code of job.check) evaluate('compile(' + JSON.stringify(code) + ')');
      return { done: true, value: {} };
    }
    evaluate(
      'session.run(' +
        JSON.stringify(job.code) +
        ',' +
        literal(job.context) +
        ',' +
        literal(job.values) +
        ')',
    );
    for (;;) {
      const jobs = vm.runtime.executePendingJobs(1000);
      if (jobs.error) throw Error('Plugin promise failed');
      const json = evaluate('session.poll()');
      if (json.length > 512_000) throw Error('Plugin result exceeds 512 kB');
      const packet = JSON.parse(json);
      if (!packet.read) return packet;
      const suspended = performance.now();
      const response = await readHost(packet);
      deadline += performance.now() - suspended;
      evaluate('session.resume(JSON.parse(' + JSON.stringify(response) + '))');
    }
  } finally {
    vm.dispose();
  }
}

self.onmessage = (event) => {
  self.onmessage = null;
  start(event.data)
    .then((packet) => self.postMessage(packet))
    .catch((error) => self.postMessage({ error: String(error).slice(0, 600) }));
};
