/** Local QueryClient instance; every MODEL refetch reads the canonical local owners. */
import {QueryClient} from '@tanstack/react-query';
import type {ApiEndpoint,MarketsProjection} from '@flashpoint/client';
import type {MarketAnalyticsData} from '../../src/api/market-queries';
export function createModelQueryClient({marketsEndpoint,marketsFor,analyticsFor}:Readonly<{marketsEndpoint:ApiEndpoint;marketsFor:()=>MarketsProjection;analyticsFor:(marketId:string)=>MarketAnalyticsData}>):QueryClient{
 const client=new QueryClient({defaultOptions:{queries:{retry:false,staleTime:Infinity,gcTime:Infinity}}}),original=client.defaultQueryOptions.bind(client);
 client.defaultQueryOptions=options=>{
  const resolved=original(options),key=resolved.queryKey;
  if(Array.isArray(key)&&key[0]==='market-analytics'&&typeof key[2]==='string'&&/^[a-f0-9]{64}$/.test(key[2])){
   // This local client's analytics keys use the MarketAnalyticsData contract.
   // The key guard cannot narrow QueryClient's caller-chosen generics; bridge only this branch.
   return {...resolved,queryFn:async():Promise<MarketAnalyticsData>=>analyticsFor(key[2] as string),staleTime:Infinity,gcTime:Infinity,refetchOnMount:false,refetchOnWindowFocus:false,refetchOnReconnect:false,structuralSharing:false,retry:false} as unknown as typeof resolved;
  }
  // Visibility recovery explicitly refetches even when polling/focus refetches are off.
  // Keep that path on the MODEL projection rather than the SDK's live endpoint reader.
  if(Array.isArray(key)&&key.length===2&&key[0]==='markets'&&key[1]===marketsEndpoint)return {...resolved,queryFn:async():Promise<MarketsProjection>=>marketsFor(),staleTime:Infinity,gcTime:Infinity,refetchInterval:false,refetchOnMount:false,refetchOnWindowFocus:false,refetchOnReconnect:false,structuralSharing:false,retry:false} as unknown as typeof resolved;
  return resolved;
 };
 return client;
}
