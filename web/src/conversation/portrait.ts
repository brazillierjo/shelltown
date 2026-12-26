// Animated portrait of the agent in the conversation header: the world provides it (`ConversationContext.portrait`, see pixel/portrait.ts).
export interface Portrait { canvas: HTMLCanvasElement; setSeed(seed: number): void; setLook?(look: unknown[] | null): void; start(): void; stop(): void }
