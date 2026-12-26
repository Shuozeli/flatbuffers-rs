//! gRPC code for C++, a port of upstream's
//! `grpc/src/compiler/cpp_generator.cc`.
//!
//! Upstream can also write mocks and put services into a namespace of their
//! own, but `flatc` has no option for either, so both are left out.
//!
//! Upstream prints the three streaming kinds with separate texts that differ
//! only in the names of [`ClientStream`] and [`ServerCall`].

use super::super::base::file;
use super::super::model::{Idl, StructDef};
use super::{
    dotted_prefix, strip_extension, strip_path, Method, Printer, Service, Streaming, Vars,
};
use crate::codegen::{CodeGenError, GeneratedFile};

const HEADER_INCLUDES: &[&str] = &[
    "grpcpp/impl/codegen/async_stream.h",
    "grpcpp/impl/codegen/async_unary_call.h",
    "grpcpp/impl/codegen/method_handler.h",
    "grpcpp/impl/codegen/proto_utils.h",
    "grpcpp/impl/codegen/rpc_method.h",
    "grpcpp/impl/codegen/service_type.h",
    "grpcpp/impl/codegen/status.h",
    "grpcpp/impl/codegen/stub_options.h",
    "grpcpp/impl/codegen/sync_stream.h",
];

const SOURCE_INCLUDES: &[&str] = &[
    "grpcpp/impl/codegen/async_stream.h",
    "grpcpp/impl/codegen/async_unary_call.h",
    "grpcpp/impl/codegen/channel_interface.h",
    "grpcpp/impl/codegen/client_unary_call.h",
    "grpcpp/impl/codegen/method_handler.h",
    "grpcpp/impl/codegen/rpc_service_method.h",
    "grpcpp/impl/codegen/service_type.h",
    "grpcpp/impl/codegen/sync_stream.h",
];

const CALLBACK_INCLUDES: &[&str] = &[
    "grpcpp/impl/codegen/callback_common.h",
    "grpcpp/impl/codegen/server_callback_handlers.h",
    "grpcpp/support/client_callback.h",
];

/// The variables of the two asynchronous versions of every client method.
const ASYNC_VERSIONS: [[(&str, &str); 5]; 2] = [
    [
        ("AsyncPrefix", "Async"),
        ("AsyncMethodParams", ", void* tag"),
        ("AsyncRawArgs", ", tag"),
        ("AsyncStart", "true"),
        ("AsyncCreateArgs", ", tag"),
    ],
    [
        ("AsyncPrefix", "PrepareAsync"),
        ("AsyncMethodParams", ""),
        ("AsyncRawArgs", ""),
        ("AsyncStart", "false"),
        ("AsyncCreateArgs", ", nullptr"),
    ],
];

pub(super) fn generate(
    idl: &Idl<'_>,
    services: &[Service<'_>],
) -> Result<Vec<GeneratedFile>, CodeGenError> {
    let opts = idl.opts;
    let schema = strip_extension(&idl.input_path);
    let schema = if opts.keep_prefix {
        schema
    } else {
        strip_path(schema)
    };
    let or = |text: &str, default: &str| {
        if text.is_empty() {
            default.to_string()
        } else {
            text.to_string()
        }
    };
    let vars = Vars::new([
        ("filename", schema),
        ("filename_identifier", &filename_identifier(schema)),
        // Upstream strips the extension twice.
        ("filename_base", strip_extension(schema)),
        (
            "message_header_ext",
            &format!(
                "{}.{}",
                or(&opts.filename_suffix, "_generated"),
                or(&opts.filename_extension, "h")
            ),
        ),
        (
            "service_header_ext",
            &format!(".grpc{}.h", opts.grpc_filename_suffix),
        ),
        ("Package", &dotted_prefix(&idl.current_namespace)),
    ]);
    let generator = Generator { idl, services };
    let path = format!("{}.grpc{}", idl.file_name, opts.grpc_filename_suffix);
    Ok(vec![
        file(format!("{path}.h"), generator.header(vars.clone())?),
        file(format!("{path}.cc"), generator.source(vars)?),
    ])
}

/// Upstream `FilenameIdentifier`: all but letters and digits in hexadecimal.
fn filename_identifier(filename: &str) -> String {
    filename
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() {
                char::from(byte).to_string()
            } else {
                format!("_{byte:02x}")
            }
        })
        .collect()
}

/// How a client streams. The variables complete the names and parameter lists
/// of its classes and methods.
struct ClientStream {
    description: &'static str,
    /// `Writer` as in `ClientWriter` and `ClientAsyncWriterFactory`.
    kind: &'static str,
    /// `Write` as in `ClientWriteReactor`.
    reactor: &'static str,
    /// Template arguments of these classes.
    types: &'static str,
    params: &'static str,
    args: &'static str,
    callback_args: &'static str,
    /// A quirk of upstream's formatting.
    async_space: &'static str,
}

impl ClientStream {
    /// `None` for methods without streaming.
    fn new(streaming: Streaming) -> Option<Self> {
        match streaming {
            Streaming::None => None,
            Streaming::Client => Some(Self {
                description: "Client",
                kind: "Writer",
                reactor: "Write",
                types: "$Request$",
                params: ", $Response$* response",
                args: ", response",
                callback_args: ", response",
                async_space: "",
            }),
            Streaming::Server => Some(Self {
                description: "Server",
                kind: "Reader",
                reactor: "Read",
                types: "$Response$",
                params: ", const $Request$& request",
                args: ", request",
                callback_args: ", &request",
                async_space: "",
            }),
            Streaming::Bidi => Some(Self {
                description: "Bidirectional",
                kind: "ReaderWriter",
                reactor: "Bidi",
                types: "$Request$, $Response$",
                params: "",
                args: "",
                callback_args: "",
                async_space: " ",
            }),
        }
    }

    fn set_vars(&self, vars: &mut Vars) {
        vars.set_all([
            ("Description", self.description),
            ("Kind", self.kind),
            ("Reactor", self.reactor),
            ("Types", self.types),
            ("Params", self.params),
            ("Args", self.args),
            ("CallbackArgs", self.callback_args),
            ("AsyncSpace", self.async_space),
        ]);
    }
}

/// How a server handles a method. All texts are templates.
struct ServerCall {
    /// Parameters after the context.
    params: &'static str,
    /// The same with the names in comments.
    unused_params: &'static str,
    /// `RequestAsync...` function of the gRPC library.
    request_async: &'static str,
    request_async_params: &'static str,
    request_async_args: &'static str,
    rpc_type: &'static str,
    handler: &'static str,
    callback_reactor: &'static str,
    callback_params: &'static str,
    callback_unused_params: &'static str,
    callback_handler: &'static str,
    callback_lambda_params: &'static str,
    callback_lambda_args: &'static str,
}

impl ServerCall {
    fn new(streaming: Streaming) -> Self {
        match streaming {
            Streaming::None => Self {
                params: "const $Request$* request, $Response$* response",
                unused_params: "const $Request$* /*request*/, $Response$* /*response*/",
                request_async: "Unary",
                request_async_params: "$Request$* request, \
                                       ::grpc::ServerAsyncResponseWriter< $Response$>* response",
                request_async_args: "request, response",
                rpc_type: "NORMAL_RPC",
                handler: "RpcMethodHandler",
                callback_reactor: "ServerUnaryReactor",
                callback_params: ", const $Request$* request, $Response$* response",
                callback_unused_params: ", const $Request$* /*request*/, $Response$* /*response*/",
                callback_handler: "CallbackUnaryHandler",
                callback_lambda_params: ", const $Request$* req, $Response$* resp",
                callback_lambda_args: ", req, resp",
            },
            Streaming::Client => Self {
                params: "::grpc::ServerReader< $Request$>* reader, $Response$* response",
                unused_params: "::grpc::ServerReader< $Request$>* /*reader*/, \
                                $Response$* /*response*/",
                request_async: "ClientStreaming",
                request_async_params: "::grpc::ServerAsyncReader< $Response$, $Request$>* reader",
                request_async_args: "reader",
                rpc_type: "CLIENT_STREAMING",
                handler: "ClientStreamingHandler",
                callback_reactor: "ServerReadReactor<$Request$>",
                callback_params: ", $Response$* response",
                callback_unused_params: ", $Response$* /*response*/",
                callback_handler: "CallbackClientStreamingHandler",
                callback_lambda_params: ", $Response$* resp",
                callback_lambda_args: ", resp",
            },
            Streaming::Server => Self {
                params: "const $Request$* request, ::grpc::ServerWriter< $Response$>* writer",
                unused_params: "const $Request$* /*request*/, \
                                ::grpc::ServerWriter< $Response$>* /*writer*/",
                request_async: "ServerStreaming",
                request_async_params: "$Request$* request, \
                                       ::grpc::ServerAsyncWriter< $Response$>* writer",
                request_async_args: "request, writer",
                rpc_type: "SERVER_STREAMING",
                handler: "ServerStreamingHandler",
                callback_reactor: "ServerWriteReactor<$Response$>",
                callback_params: ", const $Request$* request",
                callback_unused_params: ", const $Request$* /*request*/",
                callback_handler: "CallbackServerStreamingHandler",
                callback_lambda_params: ", const $Request$* req",
                callback_lambda_args: ", req",
            },
            Streaming::Bidi => Self {
                params: "::grpc::ServerReaderWriter< $Response$, $Request$>* stream",
                unused_params: "::grpc::ServerReaderWriter< $Response$, $Request$>* /*stream*/",
                request_async: "BidiStreaming",
                request_async_params: "::grpc::ServerAsyncReaderWriter< $Response$, $Request$>* \
                                       stream",
                request_async_args: "stream",
                rpc_type: "BIDI_STREAMING",
                handler: "BidiStreamingHandler",
                callback_reactor: "ServerBidiReactor<$Request$, $Response$>",
                callback_params: "",
                callback_unused_params: "",
                callback_handler: "CallbackBidiHandler",
                callback_lambda_params: "",
                callback_lambda_args: "",
            },
        }
    }

    fn set_vars(&self, vars: &mut Vars) {
        vars.set_all([
            ("ServerParams", self.params),
            ("UnusedServerParams", self.unused_params),
            ("RequestAsync", self.request_async),
            ("RequestAsyncParams", self.request_async_params),
            ("RequestAsyncArgs", self.request_async_args),
            ("RpcType", self.rpc_type),
            ("ServerHandler", self.handler),
            ("CallbackReactor", self.callback_reactor),
            ("CallbackParams", self.callback_params),
            ("UnusedCallbackParams", self.callback_unused_params),
            ("CallbackHandler", self.callback_handler),
            ("LambdaParams", self.callback_lambda_params),
            ("LambdaArgs", self.callback_lambda_args),
        ]);
    }
}

fn message(def: &StructDef) -> String {
    // Without the namespace, like upstream.
    format!("flatbuffers::grpc::Message<{}>", def.name())
}

/// The variables of every method, in declaration order.
fn method_vars(service: &Service<'_>, vars: &Vars) -> Vec<Vars> {
    let set_method = |(idx, method): (usize, &Method<'_>)| {
        let mut vars = vars.clone();
        vars.set("Idx", idx.to_string());
        vars.set("Method", method.name());
        vars.set("Request", message(method.input));
        vars.set("Response", message(method.output));
        if let Some(stream) = ClientStream::new(method.streaming) {
            stream.set_vars(&mut vars);
        }
        ServerCall::new(method.streaming).set_vars(&mut vars);
        vars
    };
    service.methods.iter().enumerate().map(set_method).collect()
}

struct Generator<'a> {
    idl: &'a Idl<'a>,
    services: &'a [Service<'a>],
}

impl Generator<'_> {
    fn callback_api(&self) -> bool {
        self.idl.opts.grpc_callback_api
    }

    fn header(&self, mut vars: Vars) -> Result<String, CodeGenError> {
        let mut printer = Printer::new("  ");
        printer.print_lines(
            &vars,
            "// Generated by the gRPC C++ plugin.
// If you make any local change, they will be lost.
// source: $filename$
#ifndef GRPC_$filename_identifier$__INCLUDED
#define GRPC_$filename_identifier$__INCLUDED

#include \"$filename_base$$message_header_ext$\"
",
        );
        printer.print(&vars, &self.additional_headers());
        printer.text("\n");
        self.gen_includes(&mut printer, HEADER_INCLUDES);
        printer.text(
            "
namespace grpc {
class CompletionQueue;
class Channel;
class ServerCompletionQueue;
class ServerContext;
}  // namespace grpc

",
        );
        let namespace = &self.idl.current_namespace;
        for part in namespace {
            printer.text(&format!("namespace {part} {{\n"));
        }
        if !namespace.is_empty() {
            printer.text("\n");
        }

        for service in self.services {
            vars.set("Service", service.name());
            self.gen_header_service(service, &mut printer, &vars);
            printer.text("\n");
        }
        if self.callback_api() {
            printer.text(
                "// FlatBuffers: Callback API code generated.
#define FLATBUFFERS_GENERATED_GRPC_CALLBACK_API 1

",
            );
        }

        for part in namespace.iter().rev() {
            printer.text(&format!("}}  // namespace {part}\n"));
        }
        if !namespace.is_empty() {
            printer.text("\n");
        }
        printer.print(&vars, "\n#endif  // GRPC_$filename_identifier$__INCLUDED\n");
        printer.finish()
    }

    fn source(&self, mut vars: Vars) -> Result<String, CodeGenError> {
        let mut printer = Printer::new("  ");
        printer.print_lines(
            &vars,
            "// Generated by the gRPC C++ plugin.
// FlatBuffers modified generator: native gRPC callback client API enabled when --grpc-callback-api.
// source: $filename$

#include \"$filename_base$$message_header_ext$\"
#include \"$filename_base$$service_header_ext$\"

",
        );
        self.gen_includes(&mut printer, SOURCE_INCLUDES);
        let namespace = &self.idl.current_namespace;
        for part in namespace {
            printer.text(&format!("namespace {part} {{\n"));
        }
        printer.text("\n");
        for service in self.services {
            vars.set("Service", service.name());
            self.gen_source_service(service, &mut printer, &vars);
            printer.text("\n");
        }
        // Upstream closes the namespaces in the wrong order here.
        for part in namespace {
            printer.text(&format!("}}  // namespace {part}\n"));
        }
        if !namespace.is_empty() {
            printer.text("\n");
        }
        printer.finish()
    }

    fn additional_headers(&self) -> String {
        let headers = &self.idl.opts.grpc_additional_headers;
        if headers.is_empty() {
            return "#include \"flatbuffers/grpc.h\"\n".to_string();
        }
        let includes: Vec<String> = headers
            .iter()
            .map(|header| format!("#include \"{header}\""))
            .collect();
        includes.join("\n")
    }

    fn gen_includes(&self, printer: &mut Printer, headers: &[&str]) {
        let opts = self.idl.opts;
        let (left, right) = if opts.grpc_use_system_headers {
            ("<", ">")
        } else {
            ("\"", "\"")
        };
        let search_path = &opts.grpc_search_path;
        let separator = if search_path.is_empty() || search_path.ends_with('/') {
            ""
        } else {
            "/"
        };
        let callback_headers = if self.callback_api() {
            CALLBACK_INCLUDES
        } else {
            &[]
        };
        let mut vars = Vars::new([
            ("l", &format!("{left}{search_path}{separator}")),
            ("r", right),
        ]);
        for header in headers.iter().chain(callback_headers) {
            vars.set("h", *header);
            printer.print(&vars, "#include $l$$h$$r$\n");
        }
    }

    fn gen_header_service(&self, service: &Service<'_>, printer: &mut Printer, vars: &Vars) {
        let methods = method_vars(service, vars);
        let streaming = || service.methods.iter().map(|method| method.streaming);
        printer.print(vars, "class $Service$ final {\n public:\n");
        printer.indent();
        printer.print(
            vars,
            "static constexpr char const* service_full_name() {
  return \"$Package$$Service$\";
}
class StubInterface {
 public:
  virtual ~StubInterface() {}
",
        );
        printer.indent();
        for (vars, streaming) in methods.iter().zip(streaming()) {
            gen_interface_method(streaming, printer, vars);
        }
        printer.outdent();
        printer.text("private:\n");
        printer.indent();
        for (vars, streaming) in methods.iter().zip(streaming()) {
            gen_raw_interface_method(streaming, printer, vars);
        }
        printer.outdent();
        if self.callback_api() {
            printer.text("class CallbackService;\n");
        }
        printer.text(
            "};
class Stub final : public StubInterface {
 public:
  Stub(const std::shared_ptr< ::grpc::ChannelInterface>& channel);
",
        );
        printer.indent();
        for (vars, streaming) in methods.iter().zip(streaming()) {
            self.gen_stub_method(streaming, printer, vars);
        }
        printer.outdent();
        printer.text(
            "
 private:
  std::shared_ptr< ::grpc::ChannelInterface> channel_;
",
        );
        printer.indent();
        for (vars, streaming) in methods.iter().zip(streaming()) {
            gen_raw_stub_method(streaming, printer, vars);
        }
        for vars in &methods {
            printer.print(
                vars,
                "const ::grpc::internal::RpcMethod rpcmethod_$Method$_;\n",
            );
        }
        printer.outdent();
        printer.text(
            "};
static std::unique_ptr<Stub> NewStub(const std::shared_ptr< ::grpc::ChannelInterface>& channel, const ::grpc::StubOptions& options = ::grpc::StubOptions());

class Service : public ::grpc::Service {
 public:
  Service();
  virtual ~Service();
",
        );
        for vars in &methods {
            printer.print(
                vars,
                "  virtual ::grpc::Status $Method$(::grpc::ServerContext* context, $ServerParams$);\n",
            );
        }
        printer.text("};\n");
        gen_header_mixins(service, printer, &methods);
        printer.outdent();
        printer.text("};\n");

        if self.callback_api() {
            gen_header_callback_service(printer, vars, &methods);
        }
    }

    fn gen_stub_method(&self, streaming: Streaming, printer: &mut Printer, vars: &Vars) {
        if streaming == Streaming::None {
            printer.print(
                vars,
                "::grpc::Status $Method$(::grpc::ClientContext* context, const $Request$& request, $Response$* response) override;\n",
            );
            if self.callback_api() {
                printer.print(
                    vars,
                    "// Callback unary (function form). Request/response must outlive callback.
void async_$Method$(::grpc::ClientContext* context, const $Request$& request, $Response$* response, std::function<void(::grpc::Status)> on_done);
// Callback unary (reactor form).
void async_$Method$(::grpc::ClientContext* context, const $Request$& request, $Response$* response, ::grpc::ClientUnaryReactor* reactor);
",
                );
            }
            print_async(
                printer,
                vars,
                "std::unique_ptr< ::grpc::ClientAsyncResponseReader< $Response$>> $AsyncPrefix$$Method$(::grpc::ClientContext* context, const $Request$& request, ::grpc::CompletionQueue* cq) {
  return std::unique_ptr< ::grpc::ClientAsyncResponseReader< $Response$>>($AsyncPrefix$$Method$Raw(context, request, cq));
}
",
            );
            return;
        }
        printer.print(
            vars,
            "std::unique_ptr< ::grpc::Client$Kind$< $Types$>> $Method$(::grpc::ClientContext* context$Params$) {
  return std::unique_ptr< ::grpc::Client$Kind$< $Types$>>($Method$Raw(context$Args$));
}
",
        );
        if self.callback_api() {
            printer.print(
                vars,
                "// $Description$ streaming callback reactor entry.
void async_$Method$(::grpc::ClientContext* context$Params$, ::grpc::Client$Reactor$Reactor< $Types$ >* reactor);
",
            );
        }
        print_async(
            printer,
            vars,
            "std::unique_ptr< $AsyncSpace$::grpc::ClientAsync$Kind$< $Types$>> $AsyncPrefix$$Method$(::grpc::ClientContext* context$Params$, ::grpc::CompletionQueue* cq$AsyncMethodParams$) {
  return std::unique_ptr< ::grpc::ClientAsync$Kind$< $Types$>>($AsyncPrefix$$Method$Raw(context$Args$, cq$AsyncRawArgs$));
}
",
        );
    }

    fn gen_source_service(&self, service: &Service<'_>, printer: &mut Printer, vars: &Vars) {
        let methods = method_vars(service, vars);
        if !methods.is_empty() {
            printer.print(vars, "static const char* $Service$_method_names[] = {\n");
            for vars in &methods {
                printer.print(vars, "  \"/$Package$$Service$/$Method$\",\n");
            }
            printer.text("};\n\n");
        }
        printer.print(
            vars,
            "std::unique_ptr< $Service$::Stub> $Service$::NewStub(const std::shared_ptr< ::grpc::ChannelInterface>& channel, const ::grpc::StubOptions& /*options*/) {
  std::unique_ptr< $Service$::Stub> stub(new $Service$::Stub(channel));
  return stub;
}

$Service$::Stub::Stub(const std::shared_ptr< ::grpc::ChannelInterface>& channel)
  : channel_(channel)",
        );
        printer.indent();
        for vars in &methods {
            printer.print(
                vars,
                ", rpcmethod_$Method$_($Service$_method_names[$Idx$], ::grpc::internal::RpcMethod::$RpcType$, channel)\n",
            );
        }
        printer.text("{}\n\n");
        printer.outdent();

        for (vars, method) in methods.iter().zip(&service.methods) {
            self.gen_source_client_method(method.streaming, printer, vars);
        }

        printer.print(vars, "$Service$::Service::Service() {\n");
        for vars in &methods {
            printer.print(
                vars,
                "  AddMethod(new ::grpc::internal::RpcServiceMethod(
      $Service$_method_names[$Idx$],
      ::grpc::internal::RpcMethod::$RpcType$,
      new ::grpc::internal::$ServerHandler$< $Service$::Service, $Request$, $Response$>(
          std::mem_fn(&$Service$::Service::$Method$), this)));
",
            );
        }
        printer.print(vars, "}\n\n$Service$::Service::~Service() {\n}\n\n");
        for vars in &methods {
            printer.print(
                vars,
                "::grpc::Status $Service$::Service::$Method$(::grpc::ServerContext* /*context*/, $UnusedServerParams$) {
  return ::grpc::Status(::grpc::StatusCode::UNIMPLEMENTED, \"\");
}

",
            );
        }
        if self.callback_api() {
            gen_source_callback_service(printer, vars, &methods);
        }
    }

    fn gen_source_client_method(&self, streaming: Streaming, printer: &mut Printer, vars: &Vars) {
        if streaming == Streaming::None {
            printer.print(
                vars,
                "::grpc::Status $Service$::Stub::$Method$(::grpc::ClientContext* context, const $Request$& request, $Response$* response) {
  return ::grpc::internal::BlockingUnaryCall(channel_.get(), rpcmethod_$Method$_, context, request, response);
}

",
            );
            if self.callback_api() {
                printer.print(
                    vars,
                    "void $Service$::Stub::async_$Method$(::grpc::ClientContext* context, const $Request$& request, $Response$* response, std::function<void(::grpc::Status)> on_done) {
  ::grpc::internal::CallbackUnaryCall(channel_.get(), rpcmethod_$Method$_, context, &request, response, std::move(on_done));
}

void $Service$::Stub::async_$Method$(::grpc::ClientContext* context, const $Request$& request, $Response$* response, ::grpc::ClientUnaryReactor* reactor) {
  ::grpc::internal::ClientCallbackUnaryFactory::Create(channel_.get(), rpcmethod_$Method$_, context, &request, response, reactor);
}

",
                );
            }
            print_async(
                printer,
                vars,
                "::grpc::ClientAsyncResponseReader< $Response$>* $Service$::Stub::$AsyncPrefix$$Method$Raw(::grpc::ClientContext* context, const $Request$& request, ::grpc::CompletionQueue* cq) {
  return ::grpc::internal::ClientAsyncResponseReaderFactory< $Response$>::Create(channel_.get(), cq, rpcmethod_$Method$_, context, request, $AsyncStart$);
}

",
            );
            return;
        }
        printer.print(
            vars,
            "::grpc::Client$Kind$< $Types$>* $Service$::Stub::$Method$Raw(::grpc::ClientContext* context$Params$) {
  return ::grpc::internal::Client$Kind$Factory< $Types$>::Create(channel_.get(), rpcmethod_$Method$_, context$Args$);
}

",
        );
        if self.callback_api() {
            printer.print(
                vars,
                "void $Service$::Stub::async_$Method$(::grpc::ClientContext* context$Params$, ::grpc::Client$Reactor$Reactor< $Types$ >* reactor) {
  ::grpc::internal::ClientCallback$Kind$Factory< $Types$ >::Create(channel_.get(), rpcmethod_$Method$_, context$CallbackArgs$, reactor);
}

",
            );
        }
        print_async(
            printer,
            vars,
            "::grpc::ClientAsync$Kind$< $Types$>* $Service$::Stub::$AsyncPrefix$$Method$Raw(::grpc::ClientContext* context$Params$, ::grpc::CompletionQueue* cq$AsyncMethodParams$) {
  return ::grpc::internal::ClientAsync$Kind$Factory< $Types$>::Create(channel_.get(), cq, rpcmethod_$Method$_, context$Args$, $AsyncStart$$AsyncCreateArgs$);
}

",
        );
    }
}

/// Print `template` for both asynchronous versions of a method.
fn print_async(printer: &mut Printer, vars: &Vars, template: &str) {
    for version in ASYNC_VERSIONS {
        let mut vars = vars.clone();
        vars.set_all(version);
        printer.print(&vars, template);
    }
}

/// The public part of `StubInterface`.
fn gen_interface_method(streaming: Streaming, printer: &mut Printer, vars: &Vars) {
    if streaming == Streaming::None {
        printer.print(
            vars,
            "virtual ::grpc::Status $Method$(::grpc::ClientContext* context, const $Request$& request, $Response$* response) = 0;\n",
        );
        print_async(
            printer,
            vars,
            "std::unique_ptr< ::grpc::ClientAsyncResponseReaderInterface< $Response$>> $AsyncPrefix$$Method$(::grpc::ClientContext* context, const $Request$& request, ::grpc::CompletionQueue* cq) {
  return std::unique_ptr< ::grpc::ClientAsyncResponseReaderInterface< $Response$>>($AsyncPrefix$$Method$Raw(context, request, cq));
}
",
        );
        return;
    }
    printer.print(
        vars,
        "std::unique_ptr< ::grpc::Client$Kind$Interface< $Types$>> $Method$(::grpc::ClientContext* context$Params$) {
  return std::unique_ptr< ::grpc::Client$Kind$Interface< $Types$>>($Method$Raw(context$Args$));
}
",
    );
    print_async(
        printer,
        vars,
        "std::unique_ptr< ::grpc::ClientAsync$Kind$Interface< $Types$>> $AsyncPrefix$$Method$(::grpc::ClientContext* context$Params$, ::grpc::CompletionQueue* cq$AsyncMethodParams$) {
  return std::unique_ptr< ::grpc::ClientAsync$Kind$Interface< $Types$>>($AsyncPrefix$$Method$Raw(context$Args$, cq$AsyncRawArgs$));
}
",
    );
}

/// The private part of `StubInterface`.
fn gen_raw_interface_method(streaming: Streaming, printer: &mut Printer, vars: &Vars) {
    if streaming == Streaming::None {
        print_async(
            printer,
            vars,
            "virtual ::grpc::ClientAsyncResponseReaderInterface< $Response$>* $AsyncPrefix$$Method$Raw(::grpc::ClientContext* context, const $Request$& request, ::grpc::CompletionQueue* cq) = 0;\n",
        );
        return;
    }
    printer.print(
        vars,
        "virtual ::grpc::Client$Kind$Interface< $Types$>* $Method$Raw(::grpc::ClientContext* context$Params$) = 0;\n",
    );
    print_async(
        printer,
        vars,
        "virtual ::grpc::ClientAsync$Kind$Interface< $Types$>* $AsyncPrefix$$Method$Raw(::grpc::ClientContext* context$Params$, ::grpc::CompletionQueue* cq$AsyncMethodParams$) = 0;\n",
    );
}

/// The private part of `Stub`.
fn gen_raw_stub_method(streaming: Streaming, printer: &mut Printer, vars: &Vars) {
    if streaming == Streaming::None {
        print_async(
            printer,
            vars,
            "::grpc::ClientAsyncResponseReader< $Response$>* $AsyncPrefix$$Method$Raw(::grpc::ClientContext* context, const $Request$& request, ::grpc::CompletionQueue* cq) override;\n",
        );
        return;
    }
    printer.print(
        vars,
        "::grpc::Client$Kind$< $Types$>* $Method$Raw(::grpc::ClientContext* context$Params$) override;\n",
    );
    print_async(
        printer,
        vars,
        "::grpc::ClientAsync$Kind$< $Types$>* $AsyncPrefix$$Method$Raw(::grpc::ClientContext* context$Params$, ::grpc::CompletionQueue* cq$AsyncMethodParams$) override;\n",
    );
}

/// The class templates that change how a service handles one method, and the
/// `typedef`s that apply them to all methods.
fn gen_header_mixins(service: &Service<'_>, printer: &mut Printer, methods: &[Vars]) {
    let select = |selected: &dyn Fn(Streaming) -> Option<&'static str>| -> Vec<(&Vars, &str)> {
        methods
            .iter()
            .zip(&service.methods)
            .filter_map(|(vars, method)| Some((vars, selected(method.streaming)?)))
            .collect()
    };
    let unary = |streaming| (streaming == Streaming::None).then_some("WithStreamedUnaryMethod");
    let split = |streaming| (streaming == Streaming::Server).then_some("WithSplitStreamingMethod");

    for vars in methods {
        printer.print(
            vars,
            "template <class BaseClass>
class WithAsyncMethod_$Method$ : public BaseClass {
 private:
  void BaseClassMustBeDerivedFromService(const Service */*service*/) {}
 public:
  WithAsyncMethod_$Method$() {
    ::grpc::Service::MarkMethodAsync($Idx$);
  }
  ~WithAsyncMethod_$Method$() override {
    BaseClassMustBeDerivedFromService(this);
  }
  // disable synchronous version of this method
  ::grpc::Status $Method$(::grpc::ServerContext* /*context*/, $UnusedServerParams$) final override {
    abort();
    return ::grpc::Status(::grpc::StatusCode::UNIMPLEMENTED, \"\");
  }
  void Request$Method$(::grpc::ServerContext* context, $RequestAsyncParams$, ::grpc::CompletionQueue* new_call_cq, ::grpc::ServerCompletionQueue* notification_cq, void *tag) {
    ::grpc::Service::RequestAsync$RequestAsync$($Idx$, context, $RequestAsyncArgs$, new_call_cq, notification_cq, tag);
  }
};
",
        );
    }
    gen_typedef(
        printer,
        &select(&|_| Some("WithAsyncMethod")),
        "AsyncService",
    );

    for vars in methods {
        printer.print(
            vars,
            "template <class BaseClass>
class WithGenericMethod_$Method$ : public BaseClass {
 private:
  void BaseClassMustBeDerivedFromService(const Service */*service*/) {}
 public:
  WithGenericMethod_$Method$() {
    ::grpc::Service::MarkMethodGeneric($Idx$);
  }
  ~WithGenericMethod_$Method$() override {
    BaseClassMustBeDerivedFromService(this);
  }
  // disable synchronous version of this method
  ::grpc::Status $Method$(::grpc::ServerContext* /*context*/, $UnusedServerParams$) final override {
    abort();
    return ::grpc::Status(::grpc::StatusCode::UNIMPLEMENTED, \"\");
  }
};
",
        );
    }

    for (vars, _) in select(&unary) {
        printer.print(
            vars,
            "template <class BaseClass>
class WithStreamedUnaryMethod_$Method$ : public BaseClass {
 private:
  void BaseClassMustBeDerivedFromService(const Service */*service*/) {}
 public:
  WithStreamedUnaryMethod_$Method$() {
    ::grpc::Service::MarkMethodStreamed($Idx$,
      new ::grpc::internal::StreamedUnaryHandler< $Request$, $Response$>(std::bind(&WithStreamedUnaryMethod_$Method$<BaseClass>::Streamed$Method$, this, std::placeholders::_1, std::placeholders::_2)));
  }
  ~WithStreamedUnaryMethod_$Method$() override {
    BaseClassMustBeDerivedFromService(this);
  }
  // disable regular version of this method
  ::grpc::Status $Method$(::grpc::ServerContext* /*context*/, $UnusedServerParams$) final override {
    abort();
    return ::grpc::Status(::grpc::StatusCode::UNIMPLEMENTED, \"\");
  }
  // replace default version of method with streamed unary
  virtual ::grpc::Status Streamed$Method$(::grpc::ServerContext* context, ::grpc::ServerUnaryStreamer< $Request$,$Response$>* server_unary_streamer) = 0;
};
",
        );
    }
    gen_typedef(printer, &select(&unary), "StreamedUnaryService");

    for (vars, _) in select(&split) {
        printer.print(
            vars,
            "template <class BaseClass>
class WithSplitStreamingMethod_$Method$ : public BaseClass {
 private:
  void BaseClassMustBeDerivedFromService(const Service */*service*/) { }
 public:
  WithSplitStreamingMethod_$Method$() {
    ::grpc::Service::MarkMethodStreamed($Idx$,
      new ::grpc::internal::SplitServerStreamingHandler< $Request$, $Response$>(std::bind(&WithSplitStreamingMethod_$Method$<BaseClass>::Streamed$Method$, this, std::placeholders::_1, std::placeholders::_2)));
  }
  ~WithSplitStreamingMethod_$Method$() override {
    BaseClassMustBeDerivedFromService(this);
  }
  // disable regular version of this method
  ::grpc::Status $Method$(::grpc::ServerContext* /*context*/, $UnusedServerParams$) final override {
    abort();
    return ::grpc::Status(::grpc::StatusCode::UNIMPLEMENTED, \"\");
  }
  // replace default version of method with split streamed
  virtual ::grpc::Status Streamed$Method$(::grpc::ServerContext* context, ::grpc::ServerSplitStreamer< $Request$,$Response$>* server_split_streamer) = 0;
};
",
        );
    }
    gen_typedef(printer, &select(&split), "SplitStreamedService");
    gen_typedef(
        printer,
        &select(&|streaming| unary(streaming).or(split(streaming))),
        "StreamedService",
    );
}

/// `typedef With_A<With_B<Service > > name;`, printed in pieces that each get
/// the indentation, like upstream.
fn gen_typedef(printer: &mut Printer, mixins: &[(&Vars, &str)], name: &str) {
    printer.text("typedef ");
    for (vars, mixin) in mixins {
        printer.print(vars, &format!("{mixin}_$Method$<"));
    }
    printer.text("Service");
    for _ in mixins {
        printer.text(" >");
    }
    printer.text(&format!(" {name};\n"));
}

fn gen_header_callback_service(printer: &mut Printer, vars: &Vars, methods: &[Vars]) {
    printer.print(
        vars,
        "
#if defined(GRPC_CALLBACK_API_NONEXPERIMENTAL)
class $Service$::CallbackService : public ::grpc::Service {
 public:
  CallbackService();
  virtual ~CallbackService();
",
    );
    for vars in methods {
        printer.print(
            vars,
            "  virtual ::grpc::$CallbackReactor$* $Method$(::grpc::CallbackServerContext* context$CallbackParams$);\n",
        );
    }
    printer.text(
        "};
#else
// Callback API requested but not available in this gRPC version.
#endif // GRPC_CALLBACK_API_NONEXPERIMENTAL
",
    );
}

fn gen_source_callback_service(printer: &mut Printer, vars: &Vars, methods: &[Vars]) {
    printer.print(
        vars,
        "#if defined(GRPC_CALLBACK_API_NONEXPERIMENTAL)
$Service$::CallbackService::CallbackService() {
",
    );
    for vars in methods {
        printer.print(
            vars,
            "  AddMethod(new ::grpc::internal::RpcServiceMethod(
      $Service$_method_names[$Idx$],
      ::grpc::internal::RpcMethod::$RpcType$,
      new ::grpc::internal::$CallbackHandler$<$Request$, $Response$>(
        [this](::grpc::CallbackServerContext* ctx$LambdaParams$) {
          return this->$Method$(ctx$LambdaArgs$);
        })));
",
        );
    }
    printer.print(
        vars,
        "}\n\n$Service$::CallbackService::~CallbackService() {}\n\n",
    );
    for vars in methods {
        printer.print(
            vars,
            "::grpc::$CallbackReactor$* $Service$::CallbackService::$Method$(::grpc::CallbackServerContext* /*context*/$UnusedCallbackParams$) {
  return nullptr; // user must override
}

",
        );
    }
    printer.text("#endif // GRPC_CALLBACK_API_NONEXPERIMENTAL\n");
}
