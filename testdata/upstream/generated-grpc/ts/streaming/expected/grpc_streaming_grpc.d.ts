// Generated GRPC code for FlatBuffers TS *** DO NOT EDIT ***
import * as flatbuffers from 'flatbuffers';
import { Response_message as Grpc_Test_Space_v1_Response_message } from './grpc/test-space/v1/response-message';
import { Request as Grpc_Test_Space_v1_Request } from './grpc/test-space/v1/request';
import { lowerCase as Grpc_Test_Space_v1_lowerCase } from './grpc/test-space/v1/lower-case';

import * as grpc from '@grpc/grpc-js';

interface IStreamKindsService extends grpc.ServiceDefinition<grpc.UntypedServiceImplementation> {
  Unary: IStreamKindsService_IUnary;
  None: IStreamKindsService_INone;
  ClientSide: IStreamKindsService_IClientSide;
  serverSide: IStreamKindsService_IserverSide;
  both_ways_XY: IStreamKindsService_Iboth_ways_XY;
  Unknown: IStreamKindsService_IUnknown;
  Idem: IStreamKindsService_IIdem;
  LastServer: IStreamKindsService_ILastServer;
}
interface IStreamKindsService_IUnary extends grpc.MethodDefinition<Grpc_Test_Space_v1_Request, Grpc_Test_Space_v1_Response_message> {
  path: string; // /Grpc.Test_Space.v1.StreamKinds/Unary
  requestStream: boolean; // false
  responseStream: boolean; // false
  requestSerialize: grpc.serialize<Grpc_Test_Space_v1_Request>;
  requestDeserialize: grpc.deserialize<Grpc_Test_Space_v1_Request>;
  responseSerialize: grpc.serialize<Grpc_Test_Space_v1_Response_message>;
  responseDeserialize: grpc.deserialize<Grpc_Test_Space_v1_Response_message>;
}

interface IStreamKindsService_INone extends grpc.MethodDefinition<Grpc_Test_Space_v1_Request, Grpc_Test_Space_v1_Response_message> {
  path: string; // /Grpc.Test_Space.v1.StreamKinds/None
  requestStream: boolean; // false
  responseStream: boolean; // false
  requestSerialize: grpc.serialize<Grpc_Test_Space_v1_Request>;
  requestDeserialize: grpc.deserialize<Grpc_Test_Space_v1_Request>;
  responseSerialize: grpc.serialize<Grpc_Test_Space_v1_Response_message>;
  responseDeserialize: grpc.deserialize<Grpc_Test_Space_v1_Response_message>;
}

interface IStreamKindsService_IClientSide extends grpc.MethodDefinition<Grpc_Test_Space_v1_Request, Grpc_Test_Space_v1_Response_message> {
  path: string; // /Grpc.Test_Space.v1.StreamKinds/ClientSide
  requestStream: boolean; // true
  responseStream: boolean; // false
  requestSerialize: grpc.serialize<Grpc_Test_Space_v1_Request>;
  requestDeserialize: grpc.deserialize<Grpc_Test_Space_v1_Request>;
  responseSerialize: grpc.serialize<Grpc_Test_Space_v1_Response_message>;
  responseDeserialize: grpc.deserialize<Grpc_Test_Space_v1_Response_message>;
}

interface IStreamKindsService_IserverSide extends grpc.MethodDefinition<Grpc_Test_Space_v1_Response_message, Grpc_Test_Space_v1_Request> {
  path: string; // /Grpc.Test_Space.v1.StreamKinds/serverSide
  requestStream: boolean; // false
  responseStream: boolean; // true
  requestSerialize: grpc.serialize<Grpc_Test_Space_v1_Response_message>;
  requestDeserialize: grpc.deserialize<Grpc_Test_Space_v1_Response_message>;
  responseSerialize: grpc.serialize<Grpc_Test_Space_v1_Request>;
  responseDeserialize: grpc.deserialize<Grpc_Test_Space_v1_Request>;
}

interface IStreamKindsService_Iboth_ways_XY extends grpc.MethodDefinition<Grpc_Test_Space_v1_lowerCase, Grpc_Test_Space_v1_lowerCase> {
  path: string; // /Grpc.Test_Space.v1.StreamKinds/both_ways_XY
  requestStream: boolean; // true
  responseStream: boolean; // true
  requestSerialize: grpc.serialize<Grpc_Test_Space_v1_lowerCase>;
  requestDeserialize: grpc.deserialize<Grpc_Test_Space_v1_lowerCase>;
  responseSerialize: grpc.serialize<Grpc_Test_Space_v1_lowerCase>;
  responseDeserialize: grpc.deserialize<Grpc_Test_Space_v1_lowerCase>;
}

interface IStreamKindsService_IUnknown extends grpc.MethodDefinition<Grpc_Test_Space_v1_Request, Grpc_Test_Space_v1_Request> {
  path: string; // /Grpc.Test_Space.v1.StreamKinds/Unknown
  requestStream: boolean; // false
  responseStream: boolean; // false
  requestSerialize: grpc.serialize<Grpc_Test_Space_v1_Request>;
  requestDeserialize: grpc.deserialize<Grpc_Test_Space_v1_Request>;
  responseSerialize: grpc.serialize<Grpc_Test_Space_v1_Request>;
  responseDeserialize: grpc.deserialize<Grpc_Test_Space_v1_Request>;
}

interface IStreamKindsService_IIdem extends grpc.MethodDefinition<Grpc_Test_Space_v1_Request, Grpc_Test_Space_v1_lowerCase> {
  path: string; // /Grpc.Test_Space.v1.StreamKinds/Idem
  requestStream: boolean; // false
  responseStream: boolean; // false
  requestSerialize: grpc.serialize<Grpc_Test_Space_v1_Request>;
  requestDeserialize: grpc.deserialize<Grpc_Test_Space_v1_Request>;
  responseSerialize: grpc.serialize<Grpc_Test_Space_v1_lowerCase>;
  responseDeserialize: grpc.deserialize<Grpc_Test_Space_v1_lowerCase>;
}

interface IStreamKindsService_ILastServer extends grpc.MethodDefinition<Grpc_Test_Space_v1_Request, Grpc_Test_Space_v1_lowerCase> {
  path: string; // /Grpc.Test_Space.v1.StreamKinds/LastServer
  requestStream: boolean; // false
  responseStream: boolean; // true
  requestSerialize: grpc.serialize<Grpc_Test_Space_v1_Request>;
  requestDeserialize: grpc.deserialize<Grpc_Test_Space_v1_Request>;
  responseSerialize: grpc.serialize<Grpc_Test_Space_v1_lowerCase>;
  responseDeserialize: grpc.deserialize<Grpc_Test_Space_v1_lowerCase>;
}


export const StreamKindsService: IStreamKindsService;

export interface IStreamKindsServer extends grpc.UntypedServiceImplementation {
  Unary: grpc.handleUnaryCall<Grpc_Test_Space_v1_Request, Grpc_Test_Space_v1_Response_message>;
  None: grpc.handleUnaryCall<Grpc_Test_Space_v1_Request, Grpc_Test_Space_v1_Response_message>;
  ClientSide: grpc.handleClientStreamingCall<Grpc_Test_Space_v1_Request, Grpc_Test_Space_v1_Response_message>;
  serverSide: grpc.handleServerStreamingCall<Grpc_Test_Space_v1_Response_message, Grpc_Test_Space_v1_Request>;
  both_ways_XY: grpc.handleBidiStreamingCall<Grpc_Test_Space_v1_lowerCase, Grpc_Test_Space_v1_lowerCase>;
  Unknown: grpc.handleUnaryCall<Grpc_Test_Space_v1_Request, Grpc_Test_Space_v1_Request>;
  Idem: grpc.handleUnaryCall<Grpc_Test_Space_v1_Request, Grpc_Test_Space_v1_lowerCase>;
  LastServer: grpc.handleServerStreamingCall<Grpc_Test_Space_v1_Request, Grpc_Test_Space_v1_lowerCase>;
}

export interface IStreamKindsClient {
  Unary(request: Grpc_Test_Space_v1_Request, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Response_message) => void): grpc.ClientUnaryCall;
  Unary(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Response_message) => void): grpc.ClientUnaryCall;
  Unary(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Response_message) => void): grpc.ClientUnaryCall;
  None(request: Grpc_Test_Space_v1_Request, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Response_message) => void): grpc.ClientUnaryCall;
  None(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Response_message) => void): grpc.ClientUnaryCall;
  None(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Response_message) => void): grpc.ClientUnaryCall;
  ClientSide(callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Request) => void): grpc.ClientWritableStream<Grpc_Test_Space_v1_Response_message>;
  ClientSide(metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Request) => void): grpc.ClientWritableStream<Grpc_Test_Space_v1_Response_message>;
  ClientSide(options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Request) => void): grpc.ClientWritableStream<Grpc_Test_Space_v1_Response_message>;
  ClientSide(metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Request) => void): grpc.ClientWritableStream<Grpc_Test_Space_v1_Response_message>;
  serverSide(request: Grpc_Test_Space_v1_Response_message, metadata: grpc.Metadata): grpc.ClientReadableStream<Grpc_Test_Space_v1_Request>;
  serverSide(request: Grpc_Test_Space_v1_Response_message, options: Partial<grpc.CallOptions>): grpc.ClientReadableStream<Grpc_Test_Space_v1_Request>;
  both_ways_XY(): grpc.ClientDuplexStream<Grpc_Test_Space_v1_lowerCase, Grpc_Test_Space_v1_lowerCase>;
  both_ways_XY(options: Partial<grpc.CallOptions>): grpc.ClientDuplexStream<Grpc_Test_Space_v1_lowerCase, Grpc_Test_Space_v1_lowerCase>;
  both_ways_XY(metadata: grpc.Metadata, options?: Partial<grpc.CallOptions>): grpc.ClientDuplexStream<Grpc_Test_Space_v1_lowerCase, Grpc_Test_Space_v1_lowerCase>;
  Unknown(request: Grpc_Test_Space_v1_Request, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Request) => void): grpc.ClientUnaryCall;
  Unknown(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Request) => void): grpc.ClientUnaryCall;
  Unknown(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Request) => void): grpc.ClientUnaryCall;
  Idem(request: Grpc_Test_Space_v1_Request, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_lowerCase) => void): grpc.ClientUnaryCall;
  Idem(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_lowerCase) => void): grpc.ClientUnaryCall;
  Idem(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_lowerCase) => void): grpc.ClientUnaryCall;
  LastServer(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata): grpc.ClientReadableStream<Grpc_Test_Space_v1_lowerCase>;
  LastServer(request: Grpc_Test_Space_v1_Request, options: Partial<grpc.CallOptions>): grpc.ClientReadableStream<Grpc_Test_Space_v1_lowerCase>;
}

export class StreamKindsClient extends grpc.Client implements IStreamKindsClient {
  constructor(address: string, credentials: grpc.ChannelCredentials, options?: object);
  public Unary(request: Grpc_Test_Space_v1_Request, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Response_message) => void): grpc.ClientUnaryCall;
  public Unary(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Response_message) => void): grpc.ClientUnaryCall;
  public Unary(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Response_message) => void): grpc.ClientUnaryCall;
  public None(request: Grpc_Test_Space_v1_Request, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Response_message) => void): grpc.ClientUnaryCall;
  public None(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Response_message) => void): grpc.ClientUnaryCall;
  public None(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Response_message) => void): grpc.ClientUnaryCall;
  public ClientSide(callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Request) => void): grpc.ClientWritableStream<Grpc_Test_Space_v1_Response_message>;
  public ClientSide(metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Request) => void): grpc.ClientWritableStream<Grpc_Test_Space_v1_Response_message>;
  public ClientSide(options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Request) => void): grpc.ClientWritableStream<Grpc_Test_Space_v1_Response_message>;
  public ClientSide(metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Request) => void): grpc.ClientWritableStream<Grpc_Test_Space_v1_Response_message>;
  public serverSide(request: Grpc_Test_Space_v1_Response_message, metadata: grpc.Metadata): grpc.ClientReadableStream<Grpc_Test_Space_v1_Request>;
  public serverSide(request: Grpc_Test_Space_v1_Response_message, options: Partial<grpc.CallOptions>): grpc.ClientReadableStream<Grpc_Test_Space_v1_Request>;
  public both_ways_XY(): grpc.ClientDuplexStream<Grpc_Test_Space_v1_lowerCase, Grpc_Test_Space_v1_lowerCase>;
  public both_ways_XY(options: Partial<grpc.CallOptions>): grpc.ClientDuplexStream<Grpc_Test_Space_v1_lowerCase, Grpc_Test_Space_v1_lowerCase>;
  public both_ways_XY(metadata: grpc.Metadata, options?: Partial<grpc.CallOptions>): grpc.ClientDuplexStream<Grpc_Test_Space_v1_lowerCase, Grpc_Test_Space_v1_lowerCase>;
  public Unknown(request: Grpc_Test_Space_v1_Request, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Request) => void): grpc.ClientUnaryCall;
  public Unknown(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Request) => void): grpc.ClientUnaryCall;
  public Unknown(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_Request) => void): grpc.ClientUnaryCall;
  public Idem(request: Grpc_Test_Space_v1_Request, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_lowerCase) => void): grpc.ClientUnaryCall;
  public Idem(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_lowerCase) => void): grpc.ClientUnaryCall;
  public Idem(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Grpc_Test_Space_v1_lowerCase) => void): grpc.ClientUnaryCall;
  public LastServer(request: Grpc_Test_Space_v1_Request, metadata: grpc.Metadata): grpc.ClientReadableStream<Grpc_Test_Space_v1_lowerCase>;
  public LastServer(request: Grpc_Test_Space_v1_Request, options: Partial<grpc.CallOptions>): grpc.ClientReadableStream<Grpc_Test_Space_v1_lowerCase>;
}

