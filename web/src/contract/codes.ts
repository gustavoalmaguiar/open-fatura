// SPDX-License-Identifier: AGPL-3.0-or-later
// Made from servidor/contract. To change it, see docs/contrato.md.

import type { Code, Problem, WithholdingKind } from './types.ts'

/** What any request can have for an answer. */
export const commonCodes = ['invalid_request', 'other_site', 'too_large', 'internal_error', 'try_again', 'company_unavailable', 'second_copy_stopped'] as const satisfies readonly Code[]

/** What the server says about a text that isn't whole. It still needs the field. */
export const invalidCharacters: Problem & { code: 'invalid_fields' } = {
  "code": "invalid_fields",
  "detail": "Há campos por corrigir.",
  "errors": [
    {
      "code": "invalid_characters",
      "detail": "Tem caracteres que não pode ter. Escreva-o outra vez, sem o colar. Num NIF, use só letras, algarismos e o hífen normal (-).",
      "field": null,
      "line": null,
      "pointer": "",
      "value": null
    }
  ],
  "retry_after": null,
  "status": 422,
  "support_id": null,
  "to_confirm": []
}

/** The laws that a customer withholds tax by. The rate only helps, over the amount without VAT, and is
 * the one of the mainland on 28 December 2026. `null` is one that isn't shown. */
export const withholdingLaws = [
  {
    "name": "profession",
    "kind": "IRS",
    "description": "Artigo 101.º, n.º 1, alínea b), do Código do IRS",
    "percent": null
  },
  {
    "name": "services",
    "kind": "IRS",
    "description": "Artigo 101.º, n.º 1, alínea c), do Código do IRS",
    "percent": "11.5"
  },
  {
    "name": "authorship",
    "kind": "IRS",
    "description": "Artigo 101.º, n.º 1, alínea a), do Código do IRS",
    "percent": "16.5"
  },
  {
    "name": "rent",
    "kind": "IRS",
    "description": "Artigo 101.º, n.º 1, alínea e), e n.º 9, do Código do IRS",
    "percent": "25"
  },
  {
    "name": "company_rent",
    "kind": "IRC",
    "description": "Artigo 94.º, n.º 1, alínea c), do Código do IRC",
    "percent": "25"
  },
  {
    "name": "company_authorship",
    "kind": "IRC",
    "description": "Artigo 94.º, n.º 1, alínea a), do Código do IRC",
    "percent": "25"
  },
  {
    "name": "company_board",
    "kind": "IRC",
    "description": "Artigo 94.º, n.º 1, alínea d), do Código do IRC",
    "percent": "21.5"
  }
] as const satisfies readonly {
  name: string
  kind: WithholdingKind
  description: string
  percent: string | null
}[]
