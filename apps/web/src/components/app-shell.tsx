import type {ReactNode} from 'react';
import {BrandMark} from './brand/brand-mark';
import {copy} from '../copy';
import {HowItWorks,HowItWorksStrip} from './how-it-works';
import {InfoIcon} from './icons';
import {Badge} from './ui/badge';
import {Button} from './ui/button';
import {DialogTrigger} from './ui/dialog';

export type AppShellProps=Readonly<{
  children:ReactNode;
  walletSlot:ReactNode;
  activeSection?:'markets'|'leaderboard'|'profile';
  profileHref?:string;
  demoMode?:'local-rehearsal'|'devnet';
  onboarding?:boolean;
  modelLabel?:string;
  navLabels?:Readonly<Partial<Record<'markets'|'leaderboard'|'profile',string>>>;
}>;

export function AppShell({children,walletSlot,activeSection='markets',profileHref,demoMode,onboarding=true,modelLabel,navLabels}:AppShellProps) {
  const networkLabel=modelLabel??(demoMode==='local-rehearsal'?copy.localTestUsdc:demoMode==='devnet'?copy.devnetTestUsdc:copy.testUsdc);
  // DS3.3 header: brand, mono navigation, network chip, How it works and wallet in one slim matte bar.
  return <div className="app-shell shell-layout"><HowItWorks>
    <a className="skip-link" href="#main-content">{copy.skipToContent}</a>
    <header className="app-header shell-header">
      <a className="brand" href="/markets"><BrandMark/></a>
      <nav className="shell-navigation" aria-label={copy.mainNavigation}>
        <a href="/markets" aria-current={activeSection==='markets'?'page':undefined}>{navLabels?.markets??copy.live}</a>
        <a href="/leaderboard" aria-current={activeSection==='leaderboard'?'page':undefined}>{navLabels?.leaderboard??copy.leaderboard}</a>
        {profileHref&&<a href={profileHref} aria-current={activeSection==='profile'?'page':undefined}>{navLabels?.profile??copy.profile}</a>}
      </nav>
      <div className="shell-tools">
        <Badge aria-label={copy.network} className="shell-network"><i className="shell-network-dot" aria-hidden="true"/>{networkLabel}</Badge>
        <DialogTrigger asChild><Button variant="ghost" className="shell-how-trigger" aria-label={copy.howItWorks}><InfoIcon/><span>{copy.howItWorks}</span></Button></DialogTrigger>
      </div>
      <div className="wallet-slot">{walletSlot}</div>
    </header>
    <main id="main-content" tabIndex={-1}>{onboarding&&<HowItWorksStrip/>}{children}</main>
    <footer className="shell-footer">{copy.testMoneyFooter}</footer>
  </HowItWorks></div>;
}
