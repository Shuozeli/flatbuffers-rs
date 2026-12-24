// Generated GRPC code for FlatBuffers TS *** DO NOT EDIT ***
import * as flatbuffers from 'flatbuffers';
import { Response_message as Grpc_Test_Space_v1_Response_message } from './grpc/test-space/v1/response-message';
import { Request as Grpc_Test_Space_v1_Request } from './grpc/test-space/v1/request';
import { lowerCase as Grpc_Test_Space_v1_lowerCase } from './grpc/test-space/v1/lower-case';

var grpc = require('@grpc/grpc-js');

function serialize_Grpc_Test_Space_v1_Response_message(buffer_args) {
  if (!(buffer_args instanceof Grpc_Test_Space_v1_Response_message)) {
    throw new Error('Expected argument of type Response_message');
  }
  return Buffer.from(buffer_args.serialize());
}

function deserialize_Grpc_Test_Space_v1_Response_message(buffer) {
  return Grpc_Test_Space_v1_Response_message.getRootAsResponse_message(new flatbuffers.ByteBuffer(buffer))
}


function serialize_Grpc_Test_Space_v1_Request(buffer_args) {
  if (!(buffer_args instanceof Grpc_Test_Space_v1_Request)) {
    throw new Error('Expected argument of type Request');
  }
  return Buffer.from(buffer_args.serialize());
}

function deserialize_Grpc_Test_Space_v1_Request(buffer) {
  return Grpc_Test_Space_v1_Request.getRootAsRequest(new flatbuffers.ByteBuffer(buffer))
}




function serialize_Grpc_Test_Space_v1_lowerCase(buffer_args) {
  if (!(buffer_args instanceof Grpc_Test_Space_v1_lowerCase)) {
    throw new Error('Expected argument of type lowerCase');
  }
  return Buffer.from(buffer_args.serialize());
}

function deserialize_Grpc_Test_Space_v1_lowerCase(buffer) {
  return Grpc_Test_Space_v1_lowerCase.getRootAslowerCase(new flatbuffers.ByteBuffer(buffer))
}





var StreamKindsService = exports.StreamKindsService = {
  Unary: {
    path: '/Grpc.Test_Space.v1.StreamKinds/Unary',
    requestStream: false,
    responseStream: false,
    requestType: flatbuffers.ByteBuffer,
    responseType: Grpc_Test_Space_v1_Response_message,
    requestSerialize: serialize_Grpc_Test_Space_v1_Request,
    requestDeserialize: deserialize_Grpc_Test_Space_v1_Request,
    responseSerialize: serialize_Grpc_Test_Space_v1_Response_message,
    responseDeserialize: deserialize_Grpc_Test_Space_v1_Response_message,
  },
  None: {
    path: '/Grpc.Test_Space.v1.StreamKinds/None',
    requestStream: false,
    responseStream: false,
    requestType: flatbuffers.ByteBuffer,
    responseType: Grpc_Test_Space_v1_Response_message,
    requestSerialize: serialize_Grpc_Test_Space_v1_Request,
    requestDeserialize: deserialize_Grpc_Test_Space_v1_Request,
    responseSerialize: serialize_Grpc_Test_Space_v1_Response_message,
    responseDeserialize: deserialize_Grpc_Test_Space_v1_Response_message,
  },
  ClientSide: {
    path: '/Grpc.Test_Space.v1.StreamKinds/ClientSide',
    requestStream: true,
    responseStream: false,
    requestType: flatbuffers.ByteBuffer,
    responseType: Grpc_Test_Space_v1_Response_message,
    requestSerialize: serialize_Grpc_Test_Space_v1_Request,
    requestDeserialize: deserialize_Grpc_Test_Space_v1_Request,
    responseSerialize: serialize_Grpc_Test_Space_v1_Response_message,
    responseDeserialize: deserialize_Grpc_Test_Space_v1_Response_message,
  },
  serverSide: {
    path: '/Grpc.Test_Space.v1.StreamKinds/serverSide',
    requestStream: false,
    responseStream: true,
    requestType: flatbuffers.ByteBuffer,
    responseType: Grpc_Test_Space_v1_Request,
    requestSerialize: serialize_Grpc_Test_Space_v1_Response_message,
    requestDeserialize: deserialize_Grpc_Test_Space_v1_Response_message,
    responseSerialize: serialize_Grpc_Test_Space_v1_Request,
    responseDeserialize: deserialize_Grpc_Test_Space_v1_Request,
  },
  both_ways_XY: {
    path: '/Grpc.Test_Space.v1.StreamKinds/both_ways_XY',
    requestStream: true,
    responseStream: true,
    requestType: flatbuffers.ByteBuffer,
    responseType: Grpc_Test_Space_v1_lowerCase,
    requestSerialize: serialize_Grpc_Test_Space_v1_lowerCase,
    requestDeserialize: deserialize_Grpc_Test_Space_v1_lowerCase,
    responseSerialize: serialize_Grpc_Test_Space_v1_lowerCase,
    responseDeserialize: deserialize_Grpc_Test_Space_v1_lowerCase,
  },
  Unknown: {
    path: '/Grpc.Test_Space.v1.StreamKinds/Unknown',
    requestStream: false,
    responseStream: false,
    requestType: flatbuffers.ByteBuffer,
    responseType: Grpc_Test_Space_v1_Request,
    requestSerialize: serialize_Grpc_Test_Space_v1_Request,
    requestDeserialize: deserialize_Grpc_Test_Space_v1_Request,
    responseSerialize: serialize_Grpc_Test_Space_v1_Request,
    responseDeserialize: deserialize_Grpc_Test_Space_v1_Request,
  },
  Idem: {
    path: '/Grpc.Test_Space.v1.StreamKinds/Idem',
    requestStream: false,
    responseStream: false,
    requestType: flatbuffers.ByteBuffer,
    responseType: Grpc_Test_Space_v1_lowerCase,
    requestSerialize: serialize_Grpc_Test_Space_v1_Request,
    requestDeserialize: deserialize_Grpc_Test_Space_v1_Request,
    responseSerialize: serialize_Grpc_Test_Space_v1_lowerCase,
    responseDeserialize: deserialize_Grpc_Test_Space_v1_lowerCase,
  },
  LastServer: {
    path: '/Grpc.Test_Space.v1.StreamKinds/LastServer',
    requestStream: false,
    responseStream: true,
    requestType: flatbuffers.ByteBuffer,
    responseType: Grpc_Test_Space_v1_lowerCase,
    requestSerialize: serialize_Grpc_Test_Space_v1_Request,
    requestDeserialize: deserialize_Grpc_Test_Space_v1_Request,
    responseSerialize: serialize_Grpc_Test_Space_v1_lowerCase,
    responseDeserialize: deserialize_Grpc_Test_Space_v1_lowerCase,
  },
};
exports.StreamKindsClient = grpc.makeGenericClientConstructor(StreamKindsService);
