// Generated GRPC code for FlatBuffers TS *** DO NOT EDIT ***
import * as flatbuffers from 'flatbuffers';
import { Pong as Pong } from './pong';
import { Ping as Ping } from './ping';

import * as grpc from '@grpc/grpc-js';

interface IPingServiceService extends grpc.ServiceDefinition<grpc.UntypedServiceImplementation> {
  Ping: IPingServiceService_IPing;
  Stream: IPingServiceService_IStream;
  Up: IPingServiceService_IUp;
  Down: IPingServiceService_IDown;
}
interface IPingServiceService_IPing extends grpc.MethodDefinition<Ping, Pong> {
  path: string; // /PingService/Ping
  requestStream: boolean; // false
  responseStream: boolean; // false
  requestSerialize: grpc.serialize<Ping>;
  requestDeserialize: grpc.deserialize<Ping>;
  responseSerialize: grpc.serialize<Pong>;
  responseDeserialize: grpc.deserialize<Pong>;
}

interface IPingServiceService_IStream extends grpc.MethodDefinition<Ping, Pong> {
  path: string; // /PingService/Stream
  requestStream: boolean; // true
  responseStream: boolean; // true
  requestSerialize: grpc.serialize<Ping>;
  requestDeserialize: grpc.deserialize<Ping>;
  responseSerialize: grpc.serialize<Pong>;
  responseDeserialize: grpc.deserialize<Pong>;
}

interface IPingServiceService_IUp extends grpc.MethodDefinition<Ping, Pong> {
  path: string; // /PingService/Up
  requestStream: boolean; // true
  responseStream: boolean; // false
  requestSerialize: grpc.serialize<Ping>;
  requestDeserialize: grpc.deserialize<Ping>;
  responseSerialize: grpc.serialize<Pong>;
  responseDeserialize: grpc.deserialize<Pong>;
}

interface IPingServiceService_IDown extends grpc.MethodDefinition<Ping, Pong> {
  path: string; // /PingService/Down
  requestStream: boolean; // false
  responseStream: boolean; // true
  requestSerialize: grpc.serialize<Ping>;
  requestDeserialize: grpc.deserialize<Ping>;
  responseSerialize: grpc.serialize<Pong>;
  responseDeserialize: grpc.deserialize<Pong>;
}


export const PingServiceService: IPingServiceService;

export interface IPingServiceServer extends grpc.UntypedServiceImplementation {
  Ping: grpc.handleUnaryCall<Ping, Pong>;
  Stream: grpc.handleBidiStreamingCall<Ping, Pong>;
  Up: grpc.handleClientStreamingCall<Ping, Pong>;
  Down: grpc.handleServerStreamingCall<Ping, Pong>;
}

export interface IPingServiceClient {
  Ping(request: Ping, callback: (error: grpc.ServiceError | null, response: Pong) => void): grpc.ClientUnaryCall;
  Ping(request: Ping, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Pong) => void): grpc.ClientUnaryCall;
  Ping(request: Ping, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Pong) => void): grpc.ClientUnaryCall;
  Stream(): grpc.ClientDuplexStream<Ping, Pong>;
  Stream(options: Partial<grpc.CallOptions>): grpc.ClientDuplexStream<Ping, Pong>;
  Stream(metadata: grpc.Metadata, options?: Partial<grpc.CallOptions>): grpc.ClientDuplexStream<Ping, Pong>;
  Up(callback: (error: grpc.ServiceError | null, response: Ping) => void): grpc.ClientWritableStream<Pong>;
  Up(metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Ping) => void): grpc.ClientWritableStream<Pong>;
  Up(options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Ping) => void): grpc.ClientWritableStream<Pong>;
  Up(metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Ping) => void): grpc.ClientWritableStream<Pong>;
  Down(request: Ping, metadata: grpc.Metadata): grpc.ClientReadableStream<Pong>;
  Down(request: Ping, options: Partial<grpc.CallOptions>): grpc.ClientReadableStream<Pong>;
}

export class PingServiceClient extends grpc.Client implements IPingServiceClient {
  constructor(address: string, credentials: grpc.ChannelCredentials, options?: object);
  public Ping(request: Ping, callback: (error: grpc.ServiceError | null, response: Pong) => void): grpc.ClientUnaryCall;
  public Ping(request: Ping, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Pong) => void): grpc.ClientUnaryCall;
  public Ping(request: Ping, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Pong) => void): grpc.ClientUnaryCall;
  public Stream(): grpc.ClientDuplexStream<Ping, Pong>;
  public Stream(options: Partial<grpc.CallOptions>): grpc.ClientDuplexStream<Ping, Pong>;
  public Stream(metadata: grpc.Metadata, options?: Partial<grpc.CallOptions>): grpc.ClientDuplexStream<Ping, Pong>;
  public Up(callback: (error: grpc.ServiceError | null, response: Ping) => void): grpc.ClientWritableStream<Pong>;
  public Up(metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Ping) => void): grpc.ClientWritableStream<Pong>;
  public Up(options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Ping) => void): grpc.ClientWritableStream<Pong>;
  public Up(metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Ping) => void): grpc.ClientWritableStream<Pong>;
  public Down(request: Ping, metadata: grpc.Metadata): grpc.ClientReadableStream<Pong>;
  public Down(request: Ping, options: Partial<grpc.CallOptions>): grpc.ClientReadableStream<Pong>;
}

// Generated GRPC code for FlatBuffers TS *** DO NOT EDIT ***
import * as flatbuffers from 'flatbuffers';
import { Ping as Ping } from './ping';
import { Pong as Pong } from './pong';

var grpc = require('@grpc/grpc-js');

function serialize_Ping(buffer_args) {
  if (!(buffer_args instanceof Ping)) {
    throw new Error('Expected argument of type Ping');
  }
  return Buffer.from(buffer_args.serialize());
}

function deserialize_Ping(buffer) {
  return Ping.getRootAsPing(new flatbuffers.ByteBuffer(buffer))
}


function serialize_Pong(buffer_args) {
  if (!(buffer_args instanceof Pong)) {
    throw new Error('Expected argument of type Pong');
  }
  return Buffer.from(buffer_args.serialize());
}

function deserialize_Pong(buffer) {
  return Pong.getRootAsPong(new flatbuffers.ByteBuffer(buffer))
}

var SecondServiceService = exports.SecondServiceService = {
  Again: {
    path: '/SecondService/Again',
    requestStream: false,
    responseStream: false,
    requestType: flatbuffers.ByteBuffer,
    responseType: Ping,
    requestSerialize: serialize_Pong,
    requestDeserialize: deserialize_Pong,
    responseSerialize: serialize_Ping,
    responseDeserialize: deserialize_Ping,
  },
};
exports.SecondServiceClient = grpc.makeGenericClientConstructor(SecondServiceService);
