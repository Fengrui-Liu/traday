import "i18next"
import type { TranslationDict } from "./index"

declare module "i18next" {
  interface CustomTypeOptions {
    defaultNS: "translation"
    resources: {
      translation: TranslationDict
    }
  }
}
