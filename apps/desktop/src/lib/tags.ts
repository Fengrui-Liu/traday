export function tagsOf(value: string) {
  return [...new Set(value.split(/[，,、\s]+/).filter(Boolean))]
}
