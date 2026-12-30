// SPDX-License-Identifier: AGPL-3.0-or-later
import { t } from '../texts/index.ts'

/** In threes, as people say it and check it. Only the Portuguese ones have nine digits. */
export const inThrees = (nif: string): string => (/^\d{9}$/.test(nif) ? nif.replace(/(\d{3})(?=\d)/g, '$1 ') : nif)

/** Someone can ask for their NIF in the invoice and say nothing else, and then it's all that says who they are (docs/contrato.md). */
export const whoIs = ({ name, nif }: { name: string | null; nif: string | null }): string => name ?? (nif ? t.draft.customer.nif(inThrees(nif)) : '')

/** Those of a company, of the State, of an association or of a condominium. Whoever has one isn't a person. */
export const isOfEntity = (nif: string): boolean => /^[569]/.test(nif)
