// Generated GRPC code for FlatBuffers TS *** DO NOT EDIT ***
import * as flatbuffers from 'flatbuffers';
import { Only as Second_Inner_Part_Only } from './second/inner-part/only';

import * as grpc from '@grpc/grpc-js';

interface Igamma_deltaService extends grpc.ServiceDefinition<grpc.UntypedServiceImplementation> {
  Do: Igamma_deltaService_IDo;
}
interface Igamma_deltaService_IDo extends grpc.MethodDefinition<Second_Inner_Part_Only, Second_Inner_Part_Only> {
  path: string; // /Last.gamma_delta/Do
  requestStream: boolean; // true
  responseStream: boolean; // true
  requestSerialize: grpc.serialize<Second_Inner_Part_Only>;
  requestDeserialize: grpc.deserialize<Second_Inner_Part_Only>;
  responseSerialize: grpc.serialize<Second_Inner_Part_Only>;
  responseDeserialize: grpc.deserialize<Second_Inner_Part_Only>;
}


export const gamma_deltaService: Igamma_deltaService;

export interface Igamma_deltaServer extends grpc.UntypedServiceImplementation {
  Do: grpc.handleBidiStreamingCall<Second_Inner_Part_Only, Second_Inner_Part_Only>;
}

export interface Igamma_deltaClient {
  Do(): grpc.ClientDuplexStream<Second_Inner_Part_Only, Second_Inner_Part_Only>;
  Do(options: Partial<grpc.CallOptions>): grpc.ClientDuplexStream<Second_Inner_Part_Only, Second_Inner_Part_Only>;
  Do(metadata: grpc.Metadata, options?: Partial<grpc.CallOptions>): grpc.ClientDuplexStream<Second_Inner_Part_Only, Second_Inner_Part_Only>;
}

export class gamma_deltaClient extends grpc.Client implements Igamma_deltaClient {
  constructor(address: string, credentials: grpc.ChannelCredentials, options?: object);
  public Do(): grpc.ClientDuplexStream<Second_Inner_Part_Only, Second_Inner_Part_Only>;
  public Do(options: Partial<grpc.CallOptions>): grpc.ClientDuplexStream<Second_Inner_Part_Only, Second_Inner_Part_Only>;
  public Do(metadata: grpc.Metadata, options?: Partial<grpc.CallOptions>): grpc.ClientDuplexStream<Second_Inner_Part_Only, Second_Inner_Part_Only>;
}

// Generated GRPC code for FlatBuffers TS *** DO NOT EDIT ***
import * as flatbuffers from 'flatbuffers';
import { Unused as Third_Unused } from './third/unused';
import { Only as Third_Only } from './third/only';

var grpc = require('@grpc/grpc-js');

function serialize_Third_Unused(buffer_args) {
  if (!(buffer_args instanceof Third_Unused)) {
    throw new Error('Expected argument of type Unused');
  }
  return Buffer.from(buffer_args.serialize());
}

function deserialize_Third_Unused(buffer) {
  return Third_Unused.getRootAsUnused(new flatbuffers.ByteBuffer(buffer))
}


function serialize_Second_Inner_Part_Only(buffer_args) {
  if (!(buffer_args instanceof Second_Inner_Part_Only)) {
    throw new Error('Expected argument of type Only');
  }
  return Buffer.from(buffer_args.serialize());
}

function deserialize_Second_Inner_Part_Only(buffer) {
  return Second_Inner_Part_Only.getRootAsOnly(new flatbuffers.ByteBuffer(buffer))
}

var AlphaService = exports.AlphaService = {
  Back: {
    path: '/Last.Alpha/Back',
    requestStream: false,
    responseStream: false,
    requestType: flatbuffers.ByteBuffer,
    responseType: Third_Unused,
    requestSerialize: serialize_Second_Inner_Part_Only,
    requestDeserialize: deserialize_Second_Inner_Part_Only,
    responseSerialize: serialize_Third_Unused,
    responseDeserialize: deserialize_Third_Unused,
  },
};
exports.AlphaClient = grpc.makeGenericClientConstructor(AlphaService);
