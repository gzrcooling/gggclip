import { chinese } from "../i18n";

export function entry(zh: string, en: string, detail: string, english: string, controls: string[] = []) {
  return { name: chinese ? zh : en, detail: chinese ? detail : english, controls, keywords: zh + " " + en };
}

export function group(zh: string, en: string, topic: string, items: ReturnType<typeof entry>[]) {
  return { title: chinese ? zh : en, topic, items, keywords: zh + " " + en };
}

export type Section = ReturnType<typeof group>;
