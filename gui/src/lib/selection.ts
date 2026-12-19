export class LatestRequest<T> {
  private sequence = 0;

  run(
    operation: () => Promise<T>,
    apply: (value: T) => void,
    onError: (error: unknown) => void,
    onSettled?: () => void
  ): Promise<void> {
    const id = ++this.sequence;
    return (async () => {
      try {
        const value = await operation();
        if (id === this.sequence) apply(value);
      } catch (error) {
        if (id === this.sequence) onError(error);
      } finally {
        if (id === this.sequence) onSettled?.();
      }
    })();
  }

  invalidate(): void {
    this.sequence += 1;
  }
}