// Worker addresses under Trusted Types.
//
// The page's CSP enforces require-trusted-types-for 'script': `new Worker(string)` throws. The only policy
// allowed is this one (native/Host/ResourcePolicy.swift, `trusted-types shelltown-worker`), and it lets through only
// built files, at the same address as the page. It is created when this module loads: nobody can recreate it.
//
// Usage :
//   import url from './mon-travailleur.ts?worker&url';
//   new Worker(workerScriptURL(url), { type: 'module' });

interface TrustedTypePolicyLike {
  createScriptURL(input: string): string;
}

interface TrustedTypesScope {
  trustedTypes?: { createPolicy(name: string, rules: { createScriptURL(input: string): string }): TrustedTypePolicyLike };
}

function checked(input: string): string {
  const url = new URL(input, location.href);
  const page = new URL(location.href);
  const sameSite = url.protocol === page.protocol && url.host === page.host;
  // With the development server, the workers are not yet in assets/.
  const built = import.meta.env.DEV || url.pathname.includes('/assets/');
  if (!sameSite || !built) throw new TypeError('worker address refused');
  return url.href;
}

const policy = (globalThis as unknown as TrustedTypesScope).trustedTypes?.createPolicy('shelltown-worker', { createScriptURL: checked });

/** Returns what `new Worker` accepts. In a development tab without CSP, a plain verified string. */
export function workerScriptURL(input: string): string {
  return policy ? policy.createScriptURL(input) : checked(input);
}
