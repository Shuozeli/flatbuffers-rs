// Generated GRPC code for FlatBuffers TS *** DO NOT EDIT ***
import * as flatbuffers from 'flatbuffers';
import { Own as Outer_Own } from './outer/own';
import { SharedRequest as Outer_SharedRequest } from './outer/shared-request';
import { SharedResponse as Shared_Types_SharedResponse } from './shared/types/shared-response';

import * as grpc from '@grpc/grpc-js';

interface IOuterServiceService extends grpc.ServiceDefinition<grpc.UntypedServiceImplementation> {
  Call: IOuterServiceService_ICall;
  Stream: IOuterServiceService_IStream;
  Plain: IOuterServiceService_IPlain;
}
interface IOuterServiceService_ICall extends grpc.MethodDefinition<Shared_Types_SharedRequest, Outer_Own> {
  path: string; // /Outer.OuterService/Call
  requestStream: boolean; // false
  responseStream: boolean; // false
  requestSerialize: grpc.serialize<Shared_Types_SharedRequest>;
  requestDeserialize: grpc.deserialize<Shared_Types_SharedRequest>;
  responseSerialize: grpc.serialize<Outer_Own>;
  responseDeserialize: grpc.deserialize<Outer_Own>;
}

interface IOuterServiceService_IStream extends grpc.MethodDefinition<Outer_Own, Shared_Types_SharedResponse> {
  path: string; // /Outer.OuterService/Stream
  requestStream: boolean; // false
  responseStream: boolean; // true
  requestSerialize: grpc.serialize<Outer_Own>;
  requestDeserialize: grpc.deserialize<Outer_Own>;
  responseSerialize: grpc.serialize<Shared_Types_SharedResponse>;
  responseDeserialize: grpc.deserialize<Shared_Types_SharedResponse>;
}

interface IOuterServiceService_IPlain extends grpc.MethodDefinition<Outer_Own, Outer_Own> {
  path: string; // /Outer.OuterService/Plain
  requestStream: boolean; // true
  responseStream: boolean; // false
  requestSerialize: grpc.serialize<Outer_Own>;
  requestDeserialize: grpc.deserialize<Outer_Own>;
  responseSerialize: grpc.serialize<Outer_Own>;
  responseDeserialize: grpc.deserialize<Outer_Own>;
}


export const OuterServiceService: IOuterServiceService;

export interface IOuterServiceServer extends grpc.UntypedServiceImplementation {
  Call: grpc.handleUnaryCall<Shared_Types_SharedRequest, Outer_Own>;
  Stream: grpc.handleServerStreamingCall<Outer_Own, Shared_Types_SharedResponse>;
  Plain: grpc.handleClientStreamingCall<Outer_Own, Outer_Own>;
}

export interface IOuterServiceClient {
  Call(request: Shared_Types_SharedRequest, callback: (error: grpc.ServiceError | null, response: Outer_Own) => void): grpc.ClientUnaryCall;
  Call(request: Shared_Types_SharedRequest, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Outer_Own) => void): grpc.ClientUnaryCall;
  Call(request: Shared_Types_SharedRequest, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Outer_Own) => void): grpc.ClientUnaryCall;
  Stream(request: Outer_Own, metadata: grpc.Metadata): grpc.ClientReadableStream<Shared_Types_SharedResponse>;
  Stream(request: Outer_Own, options: Partial<grpc.CallOptions>): grpc.ClientReadableStream<Shared_Types_SharedResponse>;
  Plain(callback: (error: grpc.ServiceError | null, response: Outer_Own) => void): grpc.ClientWritableStream<Outer_Own>;
  Plain(metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Outer_Own) => void): grpc.ClientWritableStream<Outer_Own>;
  Plain(options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Outer_Own) => void): grpc.ClientWritableStream<Outer_Own>;
  Plain(metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Outer_Own) => void): grpc.ClientWritableStream<Outer_Own>;
}

export class OuterServiceClient extends grpc.Client implements IOuterServiceClient {
  constructor(address: string, credentials: grpc.ChannelCredentials, options?: object);
  public Call(request: Shared_Types_SharedRequest, callback: (error: grpc.ServiceError | null, response: Outer_Own) => void): grpc.ClientUnaryCall;
  public Call(request: Shared_Types_SharedRequest, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Outer_Own) => void): grpc.ClientUnaryCall;
  public Call(request: Shared_Types_SharedRequest, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Outer_Own) => void): grpc.ClientUnaryCall;
  public Stream(request: Outer_Own, metadata: grpc.Metadata): grpc.ClientReadableStream<Shared_Types_SharedResponse>;
  public Stream(request: Outer_Own, options: Partial<grpc.CallOptions>): grpc.ClientReadableStream<Shared_Types_SharedResponse>;
  public Plain(callback: (error: grpc.ServiceError | null, response: Outer_Own) => void): grpc.ClientWritableStream<Outer_Own>;
  public Plain(metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Outer_Own) => void): grpc.ClientWritableStream<Outer_Own>;
  public Plain(options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Outer_Own) => void): grpc.ClientWritableStream<Outer_Own>;
  public Plain(metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Outer_Own) => void): grpc.ClientWritableStream<Outer_Own>;
}

