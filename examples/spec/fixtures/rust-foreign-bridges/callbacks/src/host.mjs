let kept

export const mapWords = (callback, text) => {
  kept = callback
  return text
    .split(" ")
    .map((word) => callback(word))
    .join(" ")
}
export const fold = (callback, initial, values) =>
  values.reduce((total, value) => callback(total, value), initial)
export const both = (first, second, value) => `${first(value)}/${second(value)}`
export const shout = (text) => `${text.toUpperCase()}!`
export const later = () => kept("late")
export const mapTask = (callback, text) =>
  text
    .split(" ")
    .map((word) => callback(word))
    .join("-")
export const fromThread = (callback) => callback("thread")
