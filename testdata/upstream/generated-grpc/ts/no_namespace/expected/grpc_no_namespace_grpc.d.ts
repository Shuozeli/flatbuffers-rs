// Generated GRPC code for FlatBuffers TS *** DO NOT EDIT ***
import * as flatbuffers from 'flatbuffers';
import { Ping as Ping } from './ping';
import { Pong as Pong } from './pong';

import * as grpc from '@grpc/grpc-js';

interface ISecondServiceService extends grpc.ServiceDefinition<grpc.UntypedServiceImplementation> {
  Again: ISecondServiceService_IAgain;
}
interface ISecondServiceService_IAgain extends grpc.MethodDefinition<Pong, Ping> {
  path: string; // /SecondService/Again
  requestStream: boolean; // false
  responseStream: boolean; // false
  requestSerialize: grpc.serialize<Pong>;
  requestDeserialize: grpc.deserialize<Pong>;
  responseSerialize: grpc.serialize<Ping>;
  responseDeserialize: grpc.deserialize<Ping>;
}


export const SecondServiceService: ISecondServiceService;

export interface ISecondServiceServer extends grpc.UntypedServiceImplementation {
  Again: grpc.handleUnaryCall<Pong, Ping>;
}

export interface ISecondServiceClient {
  Again(request: Pong, callback: (error: grpc.ServiceError | null, response: Ping) => void): grpc.ClientUnaryCall;
  Again(request: Pong, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Ping) => void): grpc.ClientUnaryCall;
  Again(request: Pong, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Ping) => void): grpc.ClientUnaryCall;
}

export class SecondServiceClient extends grpc.Client implements ISecondServiceClient {
  constructor(address: string, credentials: grpc.ChannelCredentials, options?: object);
  public Again(request: Pong, callback: (error: grpc.ServiceError | null, response: Ping) => void): grpc.ClientUnaryCall;
  public Again(request: Pong, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Ping) => void): grpc.ClientUnaryCall;
  public Again(request: Pong, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Ping) => void): grpc.ClientUnaryCall;
}

