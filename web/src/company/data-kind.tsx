// SPDX-License-Identifier: AGPL-3.0-or-later
// What kind of company it is, and what the law wants in the invoices of that kind. Nothing else is asked.
import { useState } from 'react'
import type { CompanyKind, Origin } from '../contract/types.ts'
import { ChoiceField } from '../parts/choice.tsx'
import { Field, Radios } from '../parts/field.tsx'
import { selectsWhole } from '../parts/focus.ts'
import { t } from '../texts/index.ts'
import { DataForm, problemsOf, Sure, useDataForm } from './data-form.tsx'
import { DataScreen, KindFacts, useParticulars } from './data.tsx'
import { asksEquityAgain, asksOf, changeOf, equityOf, hasCapital, hasOther, isOddKind, isSameKind, KINDS, paidOf, saysEquity, saysPaid, writtenFrom, wrongOf, type Field as Place, type Written } from './particulars.ts'
import { usePlaceOf } from './place.tsx'

const text = t.data.kind
const euro = <span className="suffix" aria-hidden="true">€</span>

export function KindScreen() {
  return usePlaceOf().role === 'admin' ? <KindForm /> : <DataScreen />
}

function KindForm() {
  const { details } = usePlaceOf()
  const save = useParticulars()
  const [written, setWritten] = useState<Written>(() => writtenFrom(details.particulars))
  const [isSure, setSure] = useState(false)
  const { kind } = written
  const data = useDataForm({
    isRight: () => Object.keys(wrongOf(written)).length === 0 && (isSure || !isOdd),
    save: (from) =>
      save(
        from,
        (now) => changeOf(written, from.particulars, now.particulars),
        (one, other) => isSameKind(one.particulars, other.particulars),
      ),
    saved: () => ({ part: 'kind', isAddress: false }),
    // Someone else saved another capital meanwhile, so this answer has to be a new one, also if it's the same.
    onRefused: (problems) => problems.some((it) => it.code === 'capital_changed') && setWritten(asksEquityAgain),
  })
  const { base, wasTried, refusal } = data
  const saved = base.particulars
  const isOdd = kind !== saved.kind && isOddKind(kind, base.name)
  const asks = kind && asksOf(kind)
  const [answer, isAllPaid] = [equityOf(written), paidOf(written)]
  const wrong = wasTried ? wrongOf(written) : {}
  const problems = problemsOf(refusal)
  const set = (change: Partial<Written>) => {
    data.touch()
    setWritten({ ...written, ...change })
  }
  const setOrigin = (field: keyof Origin) => (value: string) => set({ origin: { ...written.origin, [field]: value } })
  const errorOf = (place: Place, field: string | null = place) => {
    const why = wrong[place]
    if (why === 'missing') return place === 'answer' || place === 'is_all_paid' || place === 'kind' ? t.common.chooseOne : t.data.missing
    if (why === 'zero') return text.zero
    return why ? t.problem.number[why] : problems.find((it) => it.field === field)?.detail
  }
  /** Where each thing that the server can refuse is said. */
  const shown = ['kind', 'registry', ...(asks && hasCapital(written) ? ['capital', 'paid_in', 'equity'] : []), ...(asks?.origin ? ['origin.kind', 'origin.seat', 'origin.registry', 'origin.number'] : [])]
  const isIfAny = asks?.registry === 'if_any'
  return (
    <DataForm
      title={text.title}
      data={data}
      isInFields={problems.length > 0 && problems.every((it) => it.field !== null && shown.includes(it.field))}
      factsOf={(it) => <KindFacts particulars={it.particulars} />}
    >
      <ChoiceField
        id="data-kind-of"
        label={text.label}
        value={kind}
        groups={[{ options: KINDS.map((value) => ({ value, ...text.kinds[value] })) }]}
        onChange={(value) => {
          setSure(false)
          set({ kind: value as CompanyKind })
        }}
        error={errorOf('kind')}
      />
      {isOdd && (
        <Sure id="sure-kind" texts={[t.data.odd(base.name)]} label={t.data.oddSure} isChecked={isSure} onChange={setSure} isMissing={wasTried && !isSure} />
      )}
      {asks && (
        <Field
          label={isIfAny ? text.registryIfAny : text.registry}
          value={written.registry}
          onChange={(registry) => set({ registry })}
          error={errorOf('registry')}
          hint={isIfAny ? text.registryIfAnyHint : asks.origin ? text.certificateOfBranch : text.certificate}
          autoComplete="off"
        />
      )}
      {asks?.capital && (
        <Field
          label={asks.capital === 'asked' ? text.capital : text.capitalIfAny}
          value={written.capital}
          onChange={(capital) => set({ capital })}
          error={errorOf('capital')}
          hint={text.certificate}
          suffix={euro}
          className="third amount"
          inputMode="decimal"
          autoComplete="off"
        />
      )}
      {asks && hasCapital(written) && (
        <>
          <Radios
            label={text.isAllPaid}
            value={isAllPaid === null ? null : isAllPaid ? 'yes' : 'no'}
            options={[
              { value: 'yes', label: text.allPaid },
              { value: 'no', label: text.partPaid },
            ]}
            onChange={(it) => set(saysPaid(written, it === 'yes'))}
            hint={`${hasOther(written, 'isAllPaid') ? `${text.paidAgain} ` : ''}${text.dontKnowPaid(asks.equity)}`}
            error={wrong.is_all_paid && hasOther(written, 'isAllPaid') ? text.paidAgain : errorOf('is_all_paid', null)}
          />
          {isAllPaid === false && (
            <Field
              label={text.paidIn}
              value={written.paidIn}
              onChange={(paidIn) => set({ paidIn })}
              error={errorOf('paid_in')}
              suffix={euro}
              className="third amount"
              inputMode="decimal"
              autoComplete="off"
            />
          )}
          {asks.equity && (
            <>
              <Radios
                isDown
                label={text.equity}
                value={answer}
                options={[
                  { value: 'above', label: text.above },
                  { value: 'low', label: text.low },
                  { value: 'unknown', label: text.dontKnow },
                ]}
                onChange={(it) => set(saysEquity(written, it))}
                hint={hasOther(written, 'answer') ? text.equityAgain : text.equityHint}
                error={wrong.answer && hasOther(written, 'answer') ? text.equityAgain : errorOf('answer', answer === 'low' ? null : 'equity')}
              />
              {answer === 'low' && (
                <Field
                  label={text.howMuch}
                  value={written.equity}
                  // Another amount is another answer.
                  onChange={(equity) => set({ ...saysEquity(written, 'low'), equity })}
                  error={errorOf('equity')}
                  hint={text.howMuchHint}
                  suffix={euro}
                  className="third amount"
                  // The keyboard of `decimal` has no minus in some phones. It's still an amount, and is written again whole.
                  inputMode="text"
                  {...selectsWhole}
                  autoComplete="off"
                />
              )}
            </>
          )}
        </>
      )}
      {asks?.origin && (
        <fieldset className="origin">
          <legend>{text.origin}</legend>
          <Field label={text.originKind} value={written.origin.kind} onChange={setOrigin('kind')} error={errorOf('origin.kind')} hint={text.originKindHint} className="third" autoComplete="off" />
          <Field label={text.seat} value={written.origin.seat} onChange={setOrigin('seat')} error={errorOf('origin.seat')} hint={text.seatHint} autoComplete="off" />
          <Field label={text.originRegistry} value={written.origin.registry} onChange={setOrigin('registry')} error={errorOf('origin.registry')} autoComplete="off" />
          <Field label={text.originNumber} value={written.origin.number} onChange={setOrigin('number')} error={errorOf('origin.number')} className="third" autoComplete="off" />
        </fieldset>
      )}
      {asks?.liquidation && (
        <label className="check">
          <input type="checkbox" checked={written.inLiquidation} onChange={(event) => set({ inLiquidation: event.target.checked })} />
          <span>{asks.origin ? text.liquidationOfBranch : text.liquidation}</span>
        </label>
      )}
    </DataForm>
  )
}
