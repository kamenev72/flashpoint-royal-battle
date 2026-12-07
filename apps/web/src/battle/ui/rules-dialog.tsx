// Rules explainer (components/ui/dialog.tsx: Escape closes, focus returns to the trigger).
import {Button} from '../../components/ui/button';
import {Dialog, DialogClose, DialogContent, DialogDescription, DialogTitle, DialogTrigger} from '../../components/ui/dialog';
import {battleCopy as copy} from '../copy';

/** `model`: the MODEL source breaks ties with its seeded draw, and the dialog says so. */
export function RulesDialog({model, kop = false}: Readonly<{model: boolean; kop?: boolean}>) {
  return <Dialog>
    <DialogTrigger asChild><Button variant="secondary">{copy.rules.open}</Button></DialogTrigger>
    <DialogContent className="battle-rules">
      <DialogTitle>{copy.rules.title}</DialogTitle>
      <DialogDescription>{copy.rules.intro}</DialogDescription>
      <ol className="battle-rules-list">{copy.rules.items.map(item => <li key={item}>{item}</li>)}</ol>
      {model ? <p className="battle-note">{copy.rules.model}</p> : null}
      {kop ? <>
        <p className="battle-card-label">{copy.rules.kopTitle}</p>
        <ol className="battle-rules-list">{copy.kop.rules.map(item => <li key={item}>{item}</li>)}</ol>
      </> : null}
      <DialogClose asChild><Button variant="secondary">{copy.rules.close}</Button></DialogClose>
    </DialogContent>
  </Dialog>;
}
