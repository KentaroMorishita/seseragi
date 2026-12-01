export type Handle = { readonly name: string }
export const open = (name: string): Handle => ({ name })
export const label = (handle: Handle): string => handle.name
