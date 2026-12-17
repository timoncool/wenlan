using System;
using System.Linq;
using System.Collections.Generic;
using Microsoft.Diagnostics.Tracing;
using Microsoft.Diagnostics.Tracing.Parsers;
using Microsoft.Diagnostics.Tracing.Parsers.Kernel;
using Microsoft.Diagnostics.Tracing.Etlx;
var cpu=new Dictionary<string,int>();var stacks=new Dictionary<string,int>();
var thr=new Dictionary<int,int>();
using var log=TraceLog.OpenOrConvert(args[0]);
int id=int.Parse(args[1]);
foreach(var e in log.Events){
 if(e is not SampledProfileTraceData x || x.ProcessID!=id)continue;
 string module=x.InstructionPointerCodeAddress()?.ModuleName??"unknown";
 cpu[module]=cpu.GetValueOrDefault(module)+1;thr[e.ThreadID]=thr.GetValueOrDefault(e.ThreadID)+1;
 var frames=new List<string>();
 for(var f=e.CallStack();f!=null;f=f.Caller){
  var a=f.CodeAddress;
  if(a.ModuleName=="wenlan-server"){frames.Add((a.Address-a.ModuleFile.ImageBase).ToString("X"));if(frames.Count==4)break;}
 }
 string k=string.Join(">",frames);
 stacks[k]=stacks.GetValueOrDefault(k)+1;
}
Console.WriteLine("CPU: "+cpu.Values.Sum());
foreach(var p in cpu.OrderByDescending(k=>k.Value).Take(12))Console.WriteLine(p);
foreach(var p in thr.OrderByDescending(k=>k.Value).Take(6))Console.WriteLine(p);
foreach(var p in stacks.OrderByDescending(k=>k.Value).Take(6))Console.WriteLine(p);
