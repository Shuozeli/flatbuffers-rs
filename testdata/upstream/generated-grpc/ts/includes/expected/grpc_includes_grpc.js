// Generated GRPC code for FlatBuffers TS *** DO NOT EDIT ***
import * as flatbuffers from 'flatbuffers';
import { SharedResponse as Shared_Types_SharedResponse } from './shared/types/shared-response';
import { SharedRequest as Shared_Types_SharedRequest } from './shared/types/shared-request';

import * as grpc from '@grpc/grpc-js';

interface ISharedServiceService extends grpc.ServiceDefinition<grpc.UntypedServiceImplementation> {
  Get: ISharedServiceService_IGet;
}
interface ISharedServiceService_IGet extends grpc.MethodDefinition<Shared_Types_SharedRequest, Shared_Types_SharedResponse> {
  path: string; // /Outer.SharedService/Get
  requestStream: boolean; // false
  responseStream: boolean; // false
  requestSerialize: grpc.serialize<Shared_Types_SharedRequest>;
  requestDeserialize: grpc.deserialize<Shared_Types_SharedRequest>;
  responseSerialize: grpc.serialize<Shared_Types_SharedResponse>;
  responseDeserialize: grpc.deserialize<Shared_Types_SharedResponse>;
}


export const SharedServiceService: ISharedServiceService;

export interface ISharedServiceServer extends grpc.UntypedServiceImplementation {
  Get: grpc.handleUnaryCall<Shared_Types_SharedRequest, Shared_Types_SharedResponse>;
}

export interface ISharedServiceClient {
  Get(request: Shared_Types_SharedRequest, callback: (error: grpc.ServiceError | null, response: Shared_Types_SharedResponse) => void): grpc.ClientUnaryCall;
  Get(request: Shared_Types_SharedRequest, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Shared_Types_SharedResponse) => void): grpc.ClientUnaryCall;
  Get(request: Shared_Types_SharedRequest, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Shared_Types_SharedResponse) => void): grpc.ClientUnaryCall;
}

export class SharedServiceClient extends grpc.Client implements ISharedServiceClient {
  constructor(address: string, credentials: grpc.ChannelCredentials, options?: object);
  public Get(request: Shared_Types_SharedRequest, callback: (error: grpc.ServiceError | null, response: Shared_Types_SharedResponse) => void): grpc.ClientUnaryCall;
  public Get(request: Shared_Types_SharedRequest, metadata: grpc.Metadata, callback: (error: grpc.ServiceError | null, response: Shared_Types_SharedResponse) => void): grpc.ClientUnaryCall;
  public Get(request: Shared_Types_SharedRequest, metadata: grpc.Metadata, options: Partial<grpc.CallOptions>, callback: (error: grpc.ServiceError | null, response: Shared_Types_SharedResponse) => void): grpc.ClientUnaryCall;
}

// Generated GRPC code for FlatBuffers TS *** DO NOT EDIT ***
import * as flatbuffers from 'flatbuffers';
import { Own as Outer_Own } from './outer/own';
import { SharedRequest as Outer_SharedRequest } from './outer/shared-request';
import { SharedResponse as Shared_Types_SharedResponse } from './shared/types/shared-response';

var grpc = require('@grpc/grpc-js');

function serialize_Outer_Own(buffer_args) {
  if (!(buffer_args instanceof Outer_Own)) {
    throw new Error('Expected argument of type Own');
  }
  return Buffer.from(buffer_args.serialize());
}

function deserialize_Outer_Own(buffer) {
  return Outer_Own.getRootAsOwn(new flatbuffers.ByteBuffer(buffer))
}


function serialize_Shared_Types_SharedRequest(buffer_args) {
  if (!(buffer_args instanceof Shared_Types_SharedRequest)) {
    throw new Error('Expected argument of type SharedRequest');
  }
  return Buffer.from(buffer_args.serialize());
}

function deserialize_Shared_Types_SharedRequest(buffer) {
  return Shared_Types_SharedRequest.getRootAsSharedRequest(new flatbuffers.ByteBuffer(buffer))
}

function serialize_Shared_Types_SharedResponse(buffer_args) {
  if (!(buffer_args instanceof Shared_Types_SharedResponse)) {
    throw new Error('Expected argument of type SharedResponse');
  }
  return Buffer.from(buffer_args.serialize());
}

function deserialize_Shared_Types_SharedResponse(buffer) {
  return Shared_Types_SharedResponse.getRootAsSharedResponse(new flatbuffers.ByteBuffer(buffer))
}



var OuterServiceService = exports.OuterServiceService = {
  Call: {
    path: '/Outer.OuterService/Call',
    requestStream: false,
    responseStream: false,
    requestType: flatbuffers.ByteBuffer,
    responseType: Outer_Own,
    requestSerialize: serialize_Shared_Types_SharedRequest,
    requestDeserialize: deserialize_Shared_Types_SharedRequest,
    responseSerialize: serialize_Outer_Own,
    responseDeserialize: deserialize_Outer_Own,
  },
  Stream: {
    path: '/Outer.OuterService/Stream',
    requestStream: false,
    responseStream: true,
    requestType: flatbuffers.ByteBuffer,
    responseType: Shared_Types_SharedResponse,
    requestSerialize: serialize_Outer_Own,
    requestDeserialize: deserialize_Outer_Own,
    responseSerialize: serialize_Shared_Types_SharedResponse,
    responseDeserialize: deserialize_Shared_Types_SharedResponse,
  },
  Plain: {
    path: '/Outer.OuterService/Plain',
    requestStream: true,
    responseStream: false,
    requestType: flatbuffers.ByteBuffer,
    responseType: Outer_Own,
    requestSerialize: serialize_Outer_Own,
    requestDeserialize: deserialize_Outer_Own,
    responseSerialize: serialize_Outer_Own,
    responseDeserialize: deserialize_Outer_Own,
  },
};
exports.OuterServiceClient = grpc.makeGenericClientConstructor(OuterServiceService);
