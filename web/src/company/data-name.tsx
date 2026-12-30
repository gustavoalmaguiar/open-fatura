// SPDX-License-Identifier: AGPL-3.0-or-later
// The name, the address and the hour of the company. The NIF never changes: another one is another company.
import { useState } from 'react'
import * as requests from '../contract/requests.ts'
import type { ChangeCompany, Company } from '../contract/types.ts'
import { ChoiceField } from '../parts/choice.tsx'
import { Field } from '../parts/field.tsx'
import { fullPostalCode } from '../parts/postal-code.tsx'
import { inThrees } from '../parts/who.ts'
import { t } from '../texts/index.ts'
import { DataForm, problemsOf, Sure, useDataForm } from './data-form.tsx'
import { DataScreen, NameFacts } from './data.tsx'
import { isOddKind } from './particulars.ts'
import { usePlaceOf } from './place.tsx'
import { savePart } from './saving.ts'

const text = t.data.name
const FIELDS = ['name', 'address', 'postal_code', 'city', 'time_zone'] as const satisfies (keyof ChangeCompany)[]
const AZORES = 'Atlantic/Azores'

const isSameName = (one: Company, other: Company) => FIELDS.every((it) => one[it] === other[it])

export function NameScreen() {
  return usePlaceOf().role === 'admin' ? <NameForm /> : <DataScreen />
}

function NameForm() {
  const { company, details, ask } = usePlaceOf()
  const [values, setValues] = useState<ChangeCompany>(() => {
    const { name, address, postal_code, city, time_zone } = details
    return { name, address, postal_code, city, time_zone }
  })
  /** Of which hour, and of which name: with another one they say it again. */
  const [sureOf, setSureOf] = useState<{ zone: string | null; name: string | null }>({ zone: null, name: null })
  const body: ChangeCompany = { ...values, name: values.name.trim(), address: values.address.trim(), city: values.city.trim(), postal_code: fullPostalCode(values.postal_code.trim()) }

  const needsZone = (from: Company) => values.time_zone !== from.time_zone && sureOf.zone !== values.time_zone
  const isOdd = (from: Company) => body.name !== from.name && isOddKind(from.particulars.kind, body.name)
  const needsName = (from: Company) => isOdd(from) && sureOf.name !== body.name
  const data = useDataForm({
    isRight: () => !needsZone(data.base) && !needsName(data.base),
    save: (from) =>
      savePart(
        {
          save: (revision, it) => ask((entry) => requests.changeCompany(entry, company, revision, it)),
          read: () => ask((entry) => requests.getCompany(entry, company)),
        },
        from,
        () => body,
        isSameName,
      ),
    saved: () => ({ part: 'name', isAddress: FIELDS.some((it) => it !== 'time_zone' && body[it] !== data.base[it]) }),
  })
  const { base, wasTried, refusal } = data
  const problems = problemsOf(refusal)
  const errorOf = (field: keyof ChangeCompany) => problems.find((it) => it.field === field)?.detail
  const set = (field: keyof ChangeCompany) => (value: string) => {
    data.touch()
    setValues({ ...values, [field]: value })
  }
  const zone = values.time_zone
  const hour = zone === AZORES ? [text.zoneBack] : base.time_zone === AZORES ? [text.zoneAhead] : []
  return (
    <DataForm
      title={text.title}
      data={data}
      isInFields={problems.length > 0 && problems.every((it) => FIELDS.some((field) => field === it.field))}
      factsOf={(it) => <NameFacts {...it} />}
    >
      <Field label={text.name} value={values.name} onChange={set('name')} error={errorOf('name')} autoComplete="off" />
      {isOdd(base) && (
        <Sure
          id="sure-name"
          texts={[t.data.odd(body.name)]}
          label={t.data.oddSure}
          isChecked={sureOf.name === body.name}
          onChange={(isChecked) => setSureOf({ ...sureOf, name: isChecked ? body.name : null })}
          isMissing={wasTried && needsName(base)}
        />
      )}
      <Field label={text.nif} value={inThrees(details.nif)} onChange={() => {}} readOnly hint={text.nifHint} className="third" />
      <Field label={text.address} value={values.address} onChange={set('address')} error={errorOf('address')} hint={text.addressHint} autoComplete="off" />
      <Field label={text.postalCode} value={values.postal_code} onChange={set('postal_code')} error={errorOf('postal_code')} className="third" autoComplete="off" />
      <Field label={text.city} value={values.city} onChange={set('city')} error={errorOf('city')} autoComplete="off" />
      <ChoiceField
        id="data-zone"
        label={text.zone}
        value={zone}
        groups={[{ options: Object.entries(text.zones).map(([value, label]) => ({ value, label })) }]}
        onChange={set('time_zone')}
        error={errorOf('time_zone')}
      />
      {zone !== base.time_zone && (
        <Sure
          id="sure-zone"
          texts={[...hour, text.zoneVat(zone)]}
          label={text.zoneSure}
          isChecked={sureOf.zone === zone}
          onChange={(isChecked) => setSureOf({ ...sureOf, zone: isChecked ? zone : null })}
          isMissing={wasTried && needsZone(base)}
        />
      )}
    </DataForm>
  )
}
