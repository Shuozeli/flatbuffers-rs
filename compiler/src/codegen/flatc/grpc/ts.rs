//! gRPC code for JavaScript with TypeScript declarations, a port of upstream's
//! `grpc/src/compiler/ts_generator.cc`.

use std::collections::BTreeSet;

use super::super::base::{file, wrap_in_namespace};
use super::super::model::{Idl, StructDef};
use super::super::text::{convert_case, Case};
use super::{dotted_prefix, Method, Printer, Service, Streaming, Vars};
use crate::codegen::{CodeGenError, GeneratedFile};

const METADATA: &str = "metadata: grpc.Metadata";
const OPTIONS: &str = "options: Partial<grpc.CallOptions>";

pub(super) fn generate(
    idl: &Idl<'_>,
    services: &[Service<'_>],
) -> Result<Vec<GeneratedFile>, CodeGenError> {
    let mut files = Vec::new();
    // Upstream does not clear its buffer between two services, so the code of
    // a service follows the declarations of the previous one.
    let mut previous_interface = String::new();
    for service in services {
        let vars = Vars::new([
            ("PATH", &dotted_prefix(&idl.current_namespace)),
            ("ServiceName", service.name()),
        ]);
        let code = service_code(service, vars.clone())?;
        files.push(file(
            format!("{}_grpc.js", idl.file_name),
            format!("{previous_interface}{code}\n"),
        ));
        let interface = interface_code(service, vars)? + "\n";
        files.push(file(
            format!("{}_grpc.d.ts", idl.file_name),
            interface.clone(),
        ));
        previous_interface = interface;
    }
    Ok(files)
}

fn service_code(service: &Service<'_>, vars: Vars) -> Result<String, CodeGenError> {
    let mut printer = Printer::new("  ");
    gen_imports(
        service,
        &mut printer,
        "var grpc = require('@grpc/grpc-js');\n",
    );
    gen_serializers(service, &mut printer);
    gen_service(service, &mut printer, vars);
    printer.finish()
}

fn interface_code(service: &Service<'_>, mut vars: Vars) -> Result<String, CodeGenError> {
    let mut printer = Printer::new("  ");
    gen_imports(
        service,
        &mut printer,
        "import * as grpc from '@grpc/grpc-js';\n",
    );
    gen_main_interface(service, &mut printer, vars.clone());
    printer.text("\n");
    printer.print(&vars, "export interface I$ServiceName$Client {\n");
    printer.indent();
    vars.set("ISPUBLIC", "");
    gen_client_methods(service, &mut printer, vars.clone());
    printer.outdent();
    printer.text("}\n\n");
    printer.print(
        &vars,
        "export class $ServiceName$Client extends grpc.Client implements I$ServiceName$Client {\n",
    );
    printer.indent();
    printer.text(
        "constructor(address: string, credentials: grpc.ChannelCredentials, options?: object);\n",
    );
    vars.set("ISPUBLIC", "public ");
    gen_client_methods(service, &mut printer, vars);
    printer.outdent();
    printer.text("}\n");
    printer.finish()
}

fn alias(namespace: &[String], name: &str) -> String {
    wrap_in_namespace("", "_", namespace, name)
}

fn alias_of(def: &StructDef) -> String {
    alias(&def.def.namespace, def.name())
}

fn module_path(namespace: &[String], name: &str) -> String {
    let dasher = |text: &str| convert_case(text, Case::Dasher, Case::UpperCamel);
    let directories: String = namespace
        .iter()
        .map(|component| format!("/{}", dasher(component)))
        .collect();
    format!(".{directories}/{}", dasher(name))
}

fn set_types(vars: &mut Vars, method: &Method<'_>) {
    vars.set("MethodName", method.name());
    vars.set("OUTPUT", alias_of(method.output));
    vars.set("INPUT", alias_of(method.input));
}

fn gen_imports(service: &Service<'_>, printer: &mut Printer, grpc_import: &str) {
    printer.text(
        "// Generated GRPC code for FlatBuffers TS *** DO NOT EDIT ***
import * as flatbuffers from 'flatbuffers';
",
    );
    let mut imported = BTreeSet::new();
    for method in &service.methods {
        // Upstream uses the namespace of the output for the input, too.
        let namespace = &method.output.def.namespace;
        for name in [method.output.name(), method.input.name()] {
            if imported.insert(name) {
                printer.text(&format!(
                    "import {{ {name} as {} }} from '{}';\n",
                    alias(namespace, name),
                    module_path(namespace, name)
                ));
            }
        }
    }
    printer.text("\n");
    printer.text(grpc_import);
    printer.text("\n");
}

fn gen_serializers(service: &Service<'_>, printer: &mut Printer) {
    let mut done = BTreeSet::new();
    let mut gen_type = |printer: &mut Printer, def: &StructDef| {
        if !done.insert(def.name().to_string()) {
            return;
        }
        printer.print(
            &Vars::new([("VALUE", def.name()), ("Type", &alias_of(def))]),
            "function serialize_$Type$(buffer_args) {
  if (!(buffer_args instanceof $Type$)) {
    throw new Error('Expected argument of type $VALUE$');
  }
  return Buffer.from(buffer_args.serialize());
}

function deserialize_$Type$(buffer) {
  return $Type$.getRootAs$VALUE$(new flatbuffers.ByteBuffer(buffer))
}

",
        );
    };
    for method in &service.methods {
        gen_type(printer, method.output);
        printer.text("\n");
        gen_type(printer, method.input);
    }
}

fn set_streaming(vars: &mut Vars, streaming: Streaming) {
    vars.set("ClientStreaming", streaming.client_streams().to_string());
    vars.set("ServerStreaming", streaming.server_streams().to_string());
}

fn gen_service(service: &Service<'_>, printer: &mut Printer, mut vars: Vars) {
    vars.set("NAME", format!("{}Service", service.name()));
    printer.print(&vars, "var $NAME$ = exports.$NAME$ = {\n");
    for method in &service.methods {
        set_types(&mut vars, method);
        set_streaming(&mut vars, method.streaming);
        printer.print(
            &vars,
            "  $MethodName$: {
    path: '/$PATH$$ServiceName$/$MethodName$',
    requestStream: $ClientStreaming$,
    responseStream: $ServerStreaming$,
    requestType: flatbuffers.ByteBuffer,
    responseType: $OUTPUT$,
    requestSerialize: serialize_$INPUT$,
    requestDeserialize: deserialize_$INPUT$,
    responseSerialize: serialize_$OUTPUT$,
    responseDeserialize: deserialize_$OUTPUT$,
  },
",
        );
    }
    printer.print(
        &vars,
        "};\nexports.$ServiceName$Client = grpc.makeGenericClientConstructor($NAME$);",
    );
}

fn gen_main_interface(service: &Service<'_>, printer: &mut Printer, mut vars: Vars) {
    printer.print(
        &vars,
        "interface I$ServiceName$Service \
         extends grpc.ServiceDefinition<grpc.UntypedServiceImplementation> {\n",
    );
    for method in &service.methods {
        set_types(&mut vars, method);
        printer.print(
            &vars,
            "  $MethodName$: I$ServiceName$Service_I$MethodName$;\n",
        );
    }
    printer.text("}\n");
    for method in &service.methods {
        set_types(&mut vars, method);
        set_streaming(&mut vars, method.streaming);
        printer.print(
            &vars,
            "interface I$ServiceName$Service_I$MethodName$ extends grpc.MethodDefinition<$INPUT$, $OUTPUT$> {
  path: string; // /$PATH$$ServiceName$/$MethodName$
  requestStream: boolean; // $ClientStreaming$
  responseStream: boolean; // $ServerStreaming$
  requestSerialize: grpc.serialize<$INPUT$>;
  requestDeserialize: grpc.deserialize<$INPUT$>;
  responseSerialize: grpc.serialize<$OUTPUT$>;
  responseDeserialize: grpc.deserialize<$OUTPUT$>;
}

",
        );
    }
    printer.print(
        &vars,
        "
export const $ServiceName$Service: I$ServiceName$Service;

export interface I$ServiceName$Server extends grpc.UntypedServiceImplementation {
",
    );
    for method in &service.methods {
        set_types(&mut vars, method);
        vars.set(
            "Handler",
            match method.streaming {
                Streaming::None => "handleUnaryCall",
                Streaming::Client => "handleClientStreamingCall",
                Streaming::Server => "handleServerStreamingCall",
                Streaming::Bidi => "handleBidiStreamingCall",
            },
        );
        printer.print(
            &vars,
            "  $MethodName$: grpc.$Handler$<$INPUT$, $OUTPUT$>;\n",
        );
    }
    printer.text("}\n");
}

/// The overloads of every method of a client.
fn gen_client_methods(service: &Service<'_>, printer: &mut Printer, mut vars: Vars) {
    for method in &service.methods {
        set_types(&mut vars, method);
        let (request, overloads, result) = match method.streaming {
            Streaming::None => (
                "request: $INPUT$, ",
                vec![
                    String::new(),
                    format!("{METADATA}, "),
                    format!("{METADATA}, {OPTIONS}, "),
                ],
                "callback: (error: grpc.ServiceError | null, response: $OUTPUT$) => void): \
                 grpc.ClientUnaryCall;\n",
            ),
            // Upstream swaps the input and the output type here.
            Streaming::Client => (
                "",
                vec![
                    String::new(),
                    format!("{METADATA}, "),
                    format!("{OPTIONS}, "),
                    format!("{METADATA}, {OPTIONS}, "),
                ],
                "callback: (error: grpc.ServiceError | null, response: $INPUT$) => void): \
                 grpc.ClientWritableStream<$OUTPUT$>;\n",
            ),
            Streaming::Server => (
                "request: $INPUT$, ",
                vec![METADATA.to_string(), OPTIONS.to_string()],
                "): grpc.ClientReadableStream<$OUTPUT$>;\n",
            ),
            Streaming::Bidi => (
                "",
                vec![
                    String::new(),
                    OPTIONS.to_string(),
                    format!("{METADATA}, options?: Partial<grpc.CallOptions>"),
                ],
                "): grpc.ClientDuplexStream<$INPUT$, $OUTPUT$>;\n",
            ),
        };
        for overload in overloads {
            printer.print(
                &vars,
                &format!("$ISPUBLIC$$MethodName$({request}{overload}{result}"),
            );
        }
    }
}
