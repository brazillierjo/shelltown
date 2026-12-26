// Answers that arrive late: only the last request asked is drawn (the archive's list), and a quick message's outcome goes to the plate
// of the agent it was sent to, never to the one shown since.

/** Each request takes a ticket; an answer is drawn only while its ticket is the last one given. */
export interface Ticket { take(): number; current(n: number): boolean }
export function ticket(): Ticket {
  let last = 0;
  return { take: () => ++last, current: (n) => n === last };
}

/** Where a quick message's outcome goes: `here` when the plate still shows the agent it was sent to; `kept` when it failed while
 *  another agent (or nothing) is shown: its text waits for its own agent's plate; `dropped` when it went out (nothing to give back). */
export function quickOutcome(sentTo: string, showing: string | null, failed: boolean): 'here' | 'kept' | 'dropped' {
  if (showing === sentTo) return 'here';
  return failed ? 'kept' : 'dropped';
}
