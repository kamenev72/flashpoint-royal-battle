import type {ComponentProps} from 'react';
/** Amount presets are momentary actions; they never retain a selected state. */
export function Chip({className='',...props}:Omit<ComponentProps<'button'>,'aria-pressed'>) { return <button type="button" {...props} className={`ui-chip ${className}`}/>; }
