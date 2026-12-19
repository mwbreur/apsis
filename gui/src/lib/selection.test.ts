import { describe, expect, it } from 'vitest';
import { LatestRequest } from './selection';

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe('LatestRequest repository selection', () => {
  it('ignores a slower repository response after a newer one resolves', async () => {
    const requests = new LatestRequest<string>();
    const applied: string[] = [];
    let settled = 0;
    const slow = deferred<string>();
    const fast = deferred<string>();

    const slowRun = requests.run(
      () => slow.promise,
      (value) => applied.push(value),
      () => {},
      () => settled++
    );
    const fastRun = requests.run(
      () => fast.promise,
      (value) => applied.push(value),
      () => {},
      () => settled++
    );

    fast.resolve('fast');
    await fastRun;
    expect(applied).toEqual(['fast']);
    expect(settled).toBe(1);

    slow.resolve('slow');
    await slowRun;
    expect(applied).toEqual(['fast']);
    expect(settled).toBe(1);
  });

  it('ignores a slower repository failure after a newer one resolves', async () => {
    const requests = new LatestRequest<string>();
    const errors: unknown[] = [];
    let settled = 0;
    const slow = deferred<string>();
    const fast = deferred<string>();

    const slowRun = requests.run(
      () => slow.promise,
      () => {},
      (error) => errors.push(error),
      () => settled++
    );
    const fastRun = requests.run(
      () => fast.promise,
      () => {},
      (error) => errors.push(error),
      () => settled++
    );

    fast.resolve('fast');
    await fastRun;
    slow.reject(new Error('stale failure'));
    await slowRun;

    expect(errors).toEqual([]);
    expect(settled).toBe(1);
  });

  it('ignores responses after invalidation', async () => {
    const requests = new LatestRequest<string>();
    const applied: string[] = [];
    let settled = 0;
    const slow = deferred<string>();

    const run = requests.run(
      () => slow.promise,
      (value) => applied.push(value),
      () => {},
      () => settled++
    );
    requests.invalidate();
    slow.resolve('late');
    await run;

    expect(applied).toEqual([]);
    expect(settled).toBe(0);
  });
});

describe('LatestRequest pull-request detail selection', () => {
  it('applies only the newest PR detail and ignores stale failures', async () => {
    const requests = new LatestRequest<number>();
    const applied: number[] = [];
    const errors: unknown[] = [];
    let settled = 0;
    const slow = deferred<number>();
    const fast = deferred<number>();

    const slowRun = requests.run(
      () => slow.promise,
      (value) => applied.push(value),
      (error) => errors.push(error),
      () => settled++
    );
    const fastRun = requests.run(
      () => fast.promise,
      (value) => applied.push(value),
      (error) => errors.push(error),
      () => settled++
    );

    fast.resolve(2);
    await fastRun;
    slow.reject(new Error('stale detail failure'));
    await slowRun;

    expect(applied).toEqual([2]);
    expect(errors).toEqual([]);
    expect(settled).toBe(1);
  });
});