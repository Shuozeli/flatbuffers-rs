// Generated GRPC code for FlatBuffers TS *** DO NOT EDIT ***
import * as flatbuffers from 'flatbuffers';
import { Unused as Third_Unused } from './third/unused';
import { Only as Third_Only } from './third/only';

import * as grpc from '@grpc/grpc-js';

interface IAlphaService extends grpc.ServiceDefinition<grpc.UntypedServiceImplementation> {
  Back: IAlphaService_IBack;
}
interface IAlphaService_IBack extends grpc.MethodDefinition<Second_Inner_Part_Only, Third_Unused> {
  path: string; // /Last.Alpha/Back
  requestStream: boolean; // false
  responseStream: boolean; // false
  requestSerialize: grpc.serialize<Second_Inner_Part_Only>;
  requestDeserialize: grpc.deserialize<Second_Inner_Part_Only>;
  responseSerialize: grpc.serialize<Third_Unused>;
  responseDeserialize: grpc.deserialize<Third_Unused>;
}


export const AlphaService: IAlphaService;

export interface IAlphaServer extends grpc.UntypedServiceImplementation {
  Back: grpc.handleUnaryCall<Second_Inner_Part_Only, Third_Unused>;
}

export interface IAlphaClient {
  Back(request: Second_Inner_Part_Only, callback: (error: grpc.ServiceError | null, response: Third_Unused) => void): grpc.ClientUnaryCall;
  Back(request: Second_Inner_Part_Only, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Third_Unused) => void): grpc.ClientUnaryCall;
  Back(request: Second_Inner_Part_Only, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Third_Unused) => void): grpc.ClientUnaryCall;
}

export class AlphaClient extends grpc.Client implements IAlphaClient {
  constructor(address: string, credentials: grpc.ChannelCredentials, options?: object);
  public Back(request: Second_Inner_Part_Only, callback: (error: grpc.ServiceError | null, response: Third_Unused) => void): grpc.ClientUnaryCall;
  public Back(request: Second_Inner_Part_Only, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Third_Unused) => void): grpc.ClientUnaryCall;
  public Back(request: Second_Inner_Part_Only, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Third_Unused) => void): grpc.ClientUnaryCall;
}

