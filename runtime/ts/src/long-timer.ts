/** The longest delay that a host timer takes. A longer one fires at once. */
export const maximumTimerMilliseconds = 2_147_483_647

/** Runs the action after the delay, however long it is. Returns its stop. */
export function startTimer(
  milliseconds: number,
  action: () => void
): () => void {
  let timer: ReturnType<typeof setTimeout>
  const wait = (remaining: number): void => {
    const step = Math.min(remaining, maximumTimerMilliseconds)
    timer = setTimeout(() => {
      if (remaining > step) wait(remaining - step)
      else action()
    }, step)
  }
  wait(milliseconds)
  return () => clearTimeout(timer)
}
